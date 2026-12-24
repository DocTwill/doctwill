"""Apache Tika 4.3.0 in this process: the one reader behind every number of rule 24 (claims/CONDITIONS-040.md).

    ENV/bin/python -I -B benchmarks/engines/tika4.py FORM FILE              the output for one file
    ENV/bin/python -I -B benchmarks/engines/tika4.py --config [--macros]    the settings, for tika-app's own --config

From another program, in the same environment:

    tika = Tika(heap="1280m", processors=1)
    text = tika.convert(path, "markdown")   the text alone; an exception of Tika comes as it is
    made = tika.read(path, "markdown")      made.text, made.notices, made.error: what came before an exception, too

FORM is `markdown` (the default of Tika 4), `text` or `xhtml`, each through the handler that tika-app uses for it.
Settings: the library's defaults, with OCR off (no text recognizer, and the pages of a PDF give the text they hold).
tika-app itself turns on more when it gets no --config: macros, inline images, actions and earlier versions of a PDF,
deleted and moved text of Word files. Its own notice says that this is not the default of Tika, so none of it is on
here. `macros=True` turns on the macros of Office files and nothing else.

The environment comes from `benchmarks/speed/setup.sh tika`: the program zip of Apache beside the Python packages, on
Temurin 25.0.5.1+2, the Java runtime of every run of Tika here.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

VERSION = "4.3.0"
JAVA = "25.0.5.1+2-LTS"
# SHA-256 of the list "sha256  name" of the 112 jars on the class path, tika-app's first, then lib/ by name.
JARS_SHA256 = "bbc9a589e5b425cdffe1b3c77b03d662206360ce366c3778786c6b60c31b5d9a"
FORMS = ("markdown", "text", "xhtml")


class Made(NamedTuple):
    text: str
    notices: list[str]  # what Tika's metadata says about failures that did not stop it
    error: str | None  # the exception that ended the reading after it had given text


def configuration(macros=False):
    parsers = [{"pdf-parser": {"pages": {"text": "EXTRACT"}}}]
    if macros:
        parsers += [{"ooxml-parser": {"extractMacros": True}}, {"office-parser": {"extractMacros": True}}]
    return {"text-recognizers": [], "parsers": [*parsers, {"default-parser": {}}]}


def checked_jar(home):
    jars = [home / f"tika-app-{VERSION}.jar", *sorted((home / "lib").glob("*.jar"))]
    lines = "".join(
        f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(home).as_posix()}\n" for p in jars
    )
    if hashlib.sha256(lines.encode()).hexdigest() != JARS_SHA256:
        raise ValueError("Unexpected Tika jars")
    return jars[0]  # its manifest names the others, in the order that `java -jar` takes


class Tika:
    def __init__(self, env=None, heap=None, processors=None, macros=False, options=()):
        import jpype

        env = Path(env or sys.prefix)
        jar = checked_jar(env / f"tika-app-{VERSION}")
        lib = next(p for p in (env / "jre").rglob("libjvm.*") if p.name in ("libjvm.so", "libjvm.dylib"))
        flags = [f"-Xmx{heap}"] if heap else []
        flags += [f"-XX:ActiveProcessorCount={processors}"] if processors else []
        jpype.startJVM(str(lib), *flags, "-Djava.awt.headless=true", *options, classpath=[str(jar)])
        system = jpype.JClass("java.lang.System")
        self.java, self.vendor = (str(system.getProperty(f"java.{x}")) for x in ("runtime.version", "vendor"))
        if self.java != JAVA:
            raise ValueError(f"Unexpected Java runtime {self.java}")
        self.cls, self.failure = jpype.JClass, jpype.JException
        self.file = self.cls("java.io.File")
        self.stream = self.cls("org.apache.tika.io.TikaInputStream")
        self.metadata = self.cls("org.apache.tika.metadata.Metadata")
        self.body = self.cls("org.apache.tika.sax.BodyContentHandler")
        self.to_markdown = self.cls("org.apache.tika.sax.ToMarkdownContentHandler")
        self.writer = self.cls("java.io.StringWriter")
        self.parser_class = self.cls("org.apache.tika.parser.Parser").class_
        handle, name = tempfile.mkstemp(suffix=".json")
        try:
            with os.fdopen(handle, "w", encoding="utf-8") as f:
                json.dump(configuration(macros), f)
            self.loader = self.cls("org.apache.tika.config.loader.TikaLoader").load(self.file(name).toPath())
        finally:
            os.unlink(name)
        self.parser = self.loader.loadAutoDetectParser()

    def output(self, form):
        """(handler, what finishes it after a failure, its text), as tika-app makes them for --md, -t and -x."""
        if form == "xhtml":
            out = self.cls("java.io.ByteArrayOutputStream")()
            factory = self.cls("org.apache.tika.utils.XMLReaderUtils").getSAXTransformerFactory()
            handler = factory.newTransformerHandler()
            keys = self.cls("javax.xml.transform.OutputKeys")
            handler.getTransformer().setOutputProperty(keys.METHOD, "xml")
            handler.getTransformer().setOutputProperty(keys.INDENT, "no")
            handler.setResult(self.cls("javax.xml.transform.stream.StreamResult")(out))
            return handler, handler.endDocument, lambda: bytes(out.toByteArray()).decode("utf-8", "replace")
        out = self.writer()
        if form == "text":
            return self.body(out), lambda: None, lambda: str(out.toString())
        if form != "markdown":
            raise ValueError(form)
        inner = self.to_markdown(out)
        # It writes at the end of the document. tika-app calls this too, so that a broken file gives what was read.
        return self.body(inner), inner.writePartialContentIfUnfinished, lambda: str(out.toString())

    def parse(self, path, form):
        """(a function that gives the text, the metadata, the exception that ended the reading or None)"""
        handler, finish, text = self.output(form)
        context = self.loader.loadParseContext()  # one for each file: it counts what is embedded in it
        context.set(self.parser_class, self.parser)
        meta = self.metadata.newInstance(context)
        data = self.stream.get(self.file(str(path)).toPath(), meta)
        failure = None
        try:
            self.parser.parse(data, handler, meta, context)
            if form == "markdown":
                finish()
        except self.failure as exc:
            failure = exc
            try:
                finish()
            except self.failure:
                pass  # the first exception is the one that counts
        finally:
            data.close()
        return text, meta, failure

    def convert(self, path, form="markdown"):
        text, _, failure = self.parse(path, form)
        if failure is not None:
            raise failure
        return text()

    def read(self, path, form="markdown"):
        text, meta, failure = self.parse(path, form)
        made = text()
        if failure is not None and not made.strip():
            raise failure
        notices = [
            f"{key}: {(str(value).splitlines() or [''])[0][:160]}"
            for key in map(str, meta.names())
            if key.lower().startswith("tk:exception:")
            for value in meta.getValues(key)
        ]
        return Made(made, notices, None if failure is None else f"{type(failure).__name__}: {failure}"[:300])


def main():
    if sys.argv[1:2] == ["--config"]:
        print(json.dumps(configuration("--macros" in sys.argv), indent=1))
        return
    form, path = sys.argv[1:]
    made = Tika().read(Path(path), form)
    sys.stdout.buffer.write(made.text.encode("utf-8", "replace"))
    for line in [*made.notices, *([made.error] if made.error else [])]:
        print(line, file=sys.stderr)


if __name__ == "__main__":
    main()
