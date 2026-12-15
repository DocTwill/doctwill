# Scientific PDFs

[Per-document observations](results.csv) · [JATS hashes](witnesses.jsonl) · [Six engines on 849 original PDFs](../../comparison/results/full-papers.csv) · [Aggregate scores](../../comparison/results/papers-summary.csv)

Every reader processes the publisher PDF pinned in [papers.jsonl](../../complete/papers.jsonl). NIH NLM NCBI PubMed Central article datasets were accessed through the [PMC open-data AWS distribution](https://pmc.ncbi.nlm.nih.gov/tools/pmcaws/) on 16 December 2026. The bulk comparison uses the original files with OCR off. An independent scorer reads same-version JATS after conversion. The authoring route for the PDF questions uses original PDF pages and does not use this XML.

This is a PubTables-v2 page-pair cohort with an unusually high incidence of long tables. A separate stratum selects by journal title. The publisher lists SCIE coverage for [Journal of Clinical Medicine](https://www.mdpi.com/journal/jcm/imprint), [International Journal of Molecular Sciences](https://www.mdpi.com/journal/ijms/imprint), [Cancers](https://www.mdpi.com/journal/cancers/imprint), [Nutrients](https://www.mdpi.com/journal/nutrients/imprint) and [Sensors](https://www.mdpi.com/journal/sensors/imprint). These titles supplied 27, 19, 18, 15 and 4 inputs respectively. All five have one publisher. This does not verify article-level indexing in a particular historical year.

The body-word and numeric readings are multiset recalls over JATS paragraphs against the full output. Numeric tokens preserve signs, decimal parts and explicit percentage symbols. Titles, section names, and captions match their first twelve normalized words or the entire shorter sequence. Figures and tables include floats stored after the article body. Row matching requires at least three populated data cells, five words, and a number. The full sequence must appear in order, with whitespace and punctuation normalized. A recurring sequence can count for more than one row. A caption hit or a printed reference mention does not prove the target is linked or the image understood.

After the [field download](../../complete/README.md), set `FIELD` to that corpus and `RUN` to a new working directory. The first command downloads the independent witnesses and checks their hashes. The second consumes both stored inputs, writes measurements and exports a separate optional retrieval input folder.

~~~sh
S=benchmarks/domains/scientific
python -I "$S/fetch.py" "$RUN/jats"
python -I "$S/papers.py" "$FIELD/papers" "$RUN/jats" "$RUN/papers.csv" --dense "$RUN/journal"
python -I benchmarks/suite.py domains/scientific
~~~

The [initial ten-paper audit](../../comparison/results/science.csv) used two files per journal sorted by hash. Its cases overlap the full cohort. Do not add those counts or infer semantic question-answering quality from them.
