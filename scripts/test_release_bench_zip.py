"""What may stand in the benchmarks archive of a release, shown on a throwaway repository.

    python -I -m unittest discover -s scripts -p "test_release_*.py"

The archive holds the published question lists, which benchmarks/questions/SHA256SUMS names, and no other question, no
other answer and no document.
"""

import ast
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_release_gate import git

SCRIPT = Path(__file__).resolve().parent / "bench_zip.py"
LISTS = "benchmarks/questions/"
QUESTION = json.dumps({"id": "x-1", "question": "How many doors does the plan show?"}) + "\n"
ANSWER = json.dumps({"id": "x-1", "answerable": True, "answer": "twelve doors"}) + "\n"
EXCLUDE = next(
    ast.literal_eval(node.value)
    for node in ast.parse(SCRIPT.read_text(encoding="utf-8")).body
    if isinstance(node, ast.Assign) and ast.unparse(node.targets[0]) == "EXCLUDE"
)


class Archive(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo, self.out = Path(folder.name, "repo"), Path(folder.name, "out")
        self.repo.mkdir()
        self.out.mkdir()
        self.write("Cargo.toml", '[workspace.package]\nversion = "1.2.3"\n')
        for name in ("LICENSE-APACHE", "LICENSE-MIT", "THIRD-PARTY-NOTICES.txt", "docs/guide.md", *EXCLUDE):
            self.write(name, "text\n")
        self.write("benchmarks/scores.csv", "reader,right\na,12\n")
        self.write(LISTS + "x/questions.jsonl", QUESTION)
        self.write(LISTS + "x/answers.jsonl", ANSWER)
        self.sums("x/answers.jsonl", "x/questions.jsonl")

    def write(self, name, text):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def sums(self, *names):
        """Name these files of the published folder in its SHA256SUMS."""
        digests = [hashlib.sha256((self.repo / LISTS / n).read_bytes()).hexdigest() for n in names]
        self.write(LISTS + "SHA256SUMS", "".join(f"{d}  {n}\n" for d, n in zip(digests, names, strict=True)))

    def pack(self):
        """Commit the repository and run the program on it: ({name: bytes} of the archive, or None; what it said)."""
        git(self.repo, "init", "-q")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "all")
        r = subprocess.run(
            [sys.executable, "-I", str(SCRIPT), str(self.repo), "HEAD", str(self.out)],
            capture_output=True,
            text=True,
            check=False,
        )
        archives = list(self.out.iterdir())
        if r.returncode:
            self.assertEqual(archives, [], "refused, and an archive was written")
            return None, r.stdout + r.stderr
        with zipfile.ZipFile(archives[0]) as z:
            top = "doctwill-1.2.3-benchmarks/"
            return {n.removeprefix(top): z.read(n) for n in z.namelist() if not n.endswith("/")}, r.stdout

    def refused(self, *words):
        held, said = self.pack()
        self.assertIsNone(held, "the archive was made")
        for word in words:
            self.assertIn(word, said)

    def test_the_published_lists_are_in_it(self):
        held, said = self.pack()
        self.assertIsNotNone(held, said)
        self.assertEqual(held[LISTS + "x/questions.jsonl"].decode(), QUESTION)
        self.assertEqual(held[LISTS + "x/answers.jsonl"].decode(), ANSWER)
        self.assertIn("with 2 lists of the published questions", said)

    def test_the_examples_with_answers_stay_out(self):
        held, said = self.pack()
        self.assertIsNotNone(held, said)
        self.assertFalse(set(EXCLUDE) & set(held))

    def test_the_public_report_stays_out_of_the_document_free_archive(self):
        self.write("benchmarks/doctwill-report.pdf", "%PDF-1.7\n")
        held, said = self.pack()
        self.assertIsNotNone(held, said)
        self.assertNotIn("benchmarks/doctwill-report.pdf", held)
        self.assertIn("benchmarks/scores.csv", held)

    def test_a_report_name_in_another_directory_does_not_bypass_the_document_check(self):
        self.write("benchmarks/other/doctwill-report.pdf", "%PDF-1.7\n")
        self.refused("document file benchmarks/other/doctwill-report.pdf")

    def test_a_repository_without_published_lists_still_has_an_archive(self):
        for name in ("SHA256SUMS", "x/questions.jsonl", "x/answers.jsonl"):
            (self.repo / LISTS / name).unlink()
        held, said = self.pack()
        self.assertIsNotNone(held, said)
        self.assertIn("benchmarks/scores.csv", held)

    def test_a_question_elsewhere_is_refused(self):
        self.write("benchmarks/other/held.jsonl", QUESTION)
        self.refused("text in column 'question' of benchmarks/other/held.jsonl")

    def test_a_folder_with_a_longer_name_is_not_the_published_one(self):
        self.write("benchmarks/questions-next/x/questions.jsonl", QUESTION)
        self.refused("text in column 'question' of benchmarks/questions-next/x/questions.jsonl")

    def test_a_list_that_is_not_named_is_refused(self):
        self.write(LISTS + "y/questions.jsonl", QUESTION)
        self.refused(f"text in column 'question' of {LISTS}y/questions.jsonl")

    def test_a_list_that_changed_is_refused(self):
        self.write(LISTS + "x/questions.jsonl", QUESTION + QUESTION.replace("x-1", "x-2"))
        self.refused(f"{LISTS}x/questions.jsonl has another hash")

    def test_a_list_that_is_missing_is_refused(self):
        (self.repo / LISTS / "x/answers.jsonl").unlink()
        self.refused(f"names {LISTS}x/answers.jsonl, which is not there")

    def graded(self, rows, folder=LISTS + "graded-1/"):
        """A published list with one question, and the rows of a graded run beside it."""
        self.write(LISTS + "y/questions.jsonl", QUESTION.replace("x-1", "new-held-0001"))
        self.sums("x/answers.jsonl", "x/questions.jsonl", "y/questions.jsonl")
        self.write(folder + "y.csv", "question,withheld,reader,right\n" + rows)

    def test_rows_that_name_a_question_by_its_id_are_in_it(self):
        rows = "new-held-0001,0,load(),1\nnew-held-0001,0,Tika,0\n"
        self.graded(rows)
        held, said = self.pack()
        self.assertIsNotNone(held, said)
        self.assertTrue(held[LISTS + "graded-1/y.csv"].decode().endswith(rows))

    def test_the_id_of_a_withheld_question_is_in_it(self):
        self.graded("new-held-0001,0,load(),1\nnew-held-0002,1,load(),0\n")
        held, said = self.pack()
        self.assertIsNotNone(held, said)

    def test_a_sentence_among_the_ids_is_refused(self):
        for text in (
            "How many doors does the plan show",
            "Doors?",
            "\u6709\u5e7e\u6247\u9580",
            "new-held-0001 doors",
        ):
            for withheld in "01":
                with self.subTest(text=text, withheld=withheld):
                    self.graded(f"new-held-0001,0,load(),1\n{text},{withheld},load(),1\n")
                    self.refused(f"text in column 'question' of {LISTS}graded-1/y.csv: {text!r}")

    def test_the_id_of_a_set_that_is_not_public_is_refused(self):
        self.graded("new-held-0001,0,load(),1\nnew9-held-0001,0,load(),1\n")
        self.refused(f"text in column 'question' of {LISTS}graded-1/y.csv: 'new9-held-0001'")

    def test_an_answer_beside_an_id_is_refused(self):
        self.graded("new-held-0001,0,load(),1\n")
        self.write(LISTS + "graded-1/z.csv", "question,answer\nnew-held-0001,twelve doors\n")
        self.refused(f"text in column 'answer' of {LISTS}graded-1/z.csv: 'twelve doors'")

    def test_a_document_among_the_lists_is_refused(self):
        self.write(LISTS + "x/plan.pdf", "%PDF-1.4\n")
        self.sums("x/answers.jsonl", "x/plan.pdf", "x/questions.jsonl")
        self.refused(f"document file {LISTS}x/plan.pdf")


class Lists(unittest.TestCase):
    def test_the_lists_of_this_repository_are_whole(self):
        check = SCRIPT.parent.parent / LISTS / "check.py"
        r = subprocess.run([sys.executable, "-I", str(check)], capture_output=True, text=True, check=False)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
