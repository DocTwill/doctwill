# DocTwill as WebAssembly

The reader of DocTwill for a web page or for Node: a file goes in as bytes, its Markdown, its passages with citations and
its JSON come out. It is the Rust code of the Python package, with every format: PDF, Office, OpenDocument, CAD, Power
BI, mail, web and text. The module has no way to a file or to a connection; it asks its surroundings for a clock and for
random numbers. https://www.doctwill.com/try runs it.

```js
import { read } from "./doctwill.js";      // in Node "./node.js"

const { markdown, passages, warnings } = await read(bytes, "plant.xlsm");
console.log(passages[0].cite, passages[0].text);
```

`read()` opens `doctwill.wasm`, which lies beside the script, once: 29 MB, 7.7 with brotli. `open(source)` opens it from
elsewhere, and gives a reader with the same `read()`.

A read keeps its thread busy until it ends. In a page, read in a worker, which can be stopped:

```js
import { Background } from "./background.js";

const reader = new Background(new URL("./doctwill.wasm", import.meta.url).href, {
  progress: (loaded, size) => console.log(loaded, size),
});
const { markdown } = await reader.read(file, file.name, { outputs: ["markdown"] }, { signal });
```

`read(bytes, name, options)` takes bytes or a `Blob`. The content decides how the file is read, and the name where the
content has no mark of its own.

| Option | |
| --- | --- |
| `outputs` | `["markdown", "passages"]` by default; `"explain"` is the text of `doctwill FILE --explain`, `"json"` that of `doctwill FILE --to json` |
| `maxChars` | the most characters of a passage, 1200 by default |
| `encoding` | the encoding of a text file, where its own signs mislead |
| `maxInputBytes`, `maxArchiveBytes`, `maxOutputBytes` | limits in bytes; without them those of the library hold |

Each passage has a `cite` such as `plant.xlsm, macro Purchasing.CreateOrder, lines 1-9`, the same place as data in
`evidence`, its `text` to show, and its `indexText` to embed. The passages of a workbook come from the reader that
`ingest()` of the Python package uses, measured in characters; those of every other format are `Document.passages()`.

A file that cannot be read gives a `DocTwillError` with a sentence and a `kind`: `unsupported`, `invalid`, `limit`,
`option` or `io` for what the reader says of the file, `memory` or `depth` where the browser gives too little room.
Every read has a module of its own, so a fault ends with the file that caused it.

## What is different from the native reader

- No OCR, no video, no cache, no folders and archives: a browser starts no other program and has no file system.
- AVIF pictures: their decoder is written in C for processors. Without OCR the reader needs only their size, which it
  tells as the native reader does.
- The last digit of some calculated numbers, such as the angle of a text in a drawing: WASI has the maths functions of
  musl.
- One thread, and at most 4 GB of memory.

## The page around it

The policy of the page needs `script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'`, also for
`worker.js`, which follows the policy of its own answer. Send `doctwill.wasm` as `application/wasm`, packed: with brotli
it has about a quarter of its size. Where a server cannot do that, give `open()` or `Background` the packed files, as
`{ brotli: ADDRESS, gzip: ADDRESS }`: the page unpacks them, Chrome only the gzip file. All of it runs in Chrome 95,
Firefox 114 and Safari 16.4 or newer: they have exception handling and SIMD in WebAssembly, `DecompressionStream` and
modules in workers.

## Building it

```sh
rustup toolchain install 1.95.0 --component rust-src --target wasm32-wasip1
export WASI_SDK_PATH=/path/to/wasi-sdk        # https://github.com/WebAssembly/wasi-sdk/releases
bash bindings/web/build.sh                    # writes bindings/web/dist
node --test bindings/web/tests/read.mjs       # one file of each format, beside the native reader
```
