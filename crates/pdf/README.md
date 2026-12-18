# doctwill-pdf

This crate supplies the PDF reader used by DocTwill. Applications should use
`doctwill` for document loading, extraction limits and error handling. This
crate’s lower-level interface follows the needs of `doctwill-parsers`.

## Origin and licence

DocTwill maintains this independent fork of [PDFOxide](https://github.com/yfedoseev/pdf_oxide).
It started from the published `pdf_oxide` 0.3.78 crate in the Cargo registry,
whose SHA-256 is `95b1ecc1a60a314fbd1aea5fe8f700ec32af1efa70fef5c6879162444da3437d`.
The original project and its contributors retain their copyrights.
The fork has no official affiliation with the upstream project.

The code is available under either the [MIT licence](LICENSE-MIT) or
[Apache Licence 2.0](LICENSE-APACHE). See [NOTICE](NOTICE) for attribution
and [TRADEMARKS.md](TRADEMARKS.md) for the upstream trademark policy.

## Scope of the fork

The reader extracts text, character positions, tables, paths, outlines,
annotations, tags and images. It renders pages for DocTwill’s OCR providers.
It keeps password-based decryption and the encryption routines needed to
read a corrected in-memory copy of an encrypted file.

DocTwill fixed the feature selection to its existing reader configuration
and removed the document writer, form filling, signature tools, office
conversion, bindings, machine learning, examples and unrelated APIs.
DocTwill supplies its own OCR routing and scan diagnostics. The workspace
tests cover the reader through the same APIs used by the application.
