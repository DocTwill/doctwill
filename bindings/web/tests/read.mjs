// The browser build and the native reader give the same for one file of each format. In the main folder:
//
//   bash bindings/web/build.sh                              # writes bindings/web/dist
//   node --test bindings/web/tests/read.mjs
//
// The native answers come from `cargo run --example read`, made from the same sources.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";

const here = fileURLToPath(new URL(".", import.meta.url));
const dist = process.env.DOCTWILL_WEB ?? join(here, "../dist");
const { DocTwillError, open, read } = await import(join(dist, "node.js"));

// Formats that are text are written here, the others are small files of ours in files/.
const TEXTS = {
  "parts.csv": "Part,On hand\nP-100,12\n",
  "parts.tsv": "Part\tOn hand\nP-100\t12\n",
  "parts.json": '{"parts": [{"part": "P-100", "on hand": 12}]}',
  "parts.jsonl": '{"part": "P-100", "on hand": 12}\n{"part": "P-200", "on hand": 55}\n',
  "pump.html": "<!DOCTYPE html><title>Pump</title><h1>Pump station 3</h1><p>Two <b>pumps</b>.</p><table><tr><th>Part<th>On hand<tr><td>P-100<td>12</table>",
  "pump.xml": '<?xml version="1.0"?><pump id="3"><part name="P-100">Shaft seal</part></pump>',
  "pump.svg": '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20"><text x="2" y="15">Valve V-101</text></svg>',
  "pump.md": "# Pump station 3\n\n- shaft seal\n- bearing\n",
  "pump.txt": "Pump station 3\n\nThe shaft seal was changed.\n",
  "pump.rtf": "{\\rtf1\\ansi{\\b Pump station 3}\\par The shaft seal was changed.\\par}",
};
const files = new Map(Object.entries(TEXTS).map(([name, text]) => [name, new TextEncoder().encode(text)]));
for (const name of readdirSync(join(here, "files"))) {
  const bytes = readFileSync(join(here, "files", name));
  if (name.endsWith(".gz")) files.set(name.slice(0, -3), gunzipSync(bytes));
  else files.set(name, bytes);
}

let reader;
let folder;
const native = new Map();

before(async () => {
  reader = await open(readFileSync(join(dist, "doctwill.wasm")));
  folder = mkdtempSync(join(tmpdir(), "doctwill-web-"));
  const paths = [...files].map(([name, bytes]) => {
    writeFileSync(join(folder, name), bytes);
    return join(folder, name);
  });
  const run = ["run", "--quiet", "--release", "--locked", "-p", "doctwill-web", "--example", "read", "--", ...paths];
  const lines = execFileSync("cargo", run, { cwd: join(here, "../../.."), encoding: "utf8", maxBuffer: 2 ** 30 });
  for (const line of lines.trimEnd().split("\n")) {
    const answer = JSON.parse(line);
    native.set(answer.name, answer);
  }
});
after(() => rmSync(folder, { recursive: true }));

/** Numbers that the reader calculates can end otherwise: WASI has the maths functions of musl. */
const rounded = (text) => text.replace(/-?\d+\.\d{6,}/g, (number) => Number(number).toPrecision(6));

for (const [name, bytes] of files) {
  test(`${name} reads as in the native reader`, async () => {
    const wanted = native.get(name);
    const answer = await reader.read(bytes, name, { outputs: ["markdown", "passages", "json", "explain"] });
    assert.ok(!wanted.error, wanted.error);
    assert.ok(wanted.markdown.length > 0, "the file has text");
    assert.equal(rounded(answer.markdown), rounded(wanted.markdown));
    assert.deepEqual(answer.passages, wanted.passages);
    assert.equal(rounded(answer.json), rounded(wanted.json));
    assert.equal(rounded(answer.explain), rounded(wanted.explain));
    assert.deepEqual({ format: answer.format, sha256: answer.sha256, warnings: answer.warnings }, wanted.facts);
  });
}

test("the passages of a workbook say what its macros do", async () => {
  const { passages } = await reader.read(files.get("plant.xlsm"), "plant.xlsm", { outputs: ["passages"] });
  const macro = passages.find(({ cite }) => cite === "plant.xlsm, macro Purchasing.CreateOrder, lines 1-9");
  assert.match(macro.text, /Starts when you click the button “Create order”/);
});

test("the short reading has each passage once, with its place above it", async () => {
  const { explain, markdown } = await reader.read(files.get("plant.xlsm"), "plant.xlsm", { outputs: ["explain"] });
  assert.equal(markdown, undefined);
  assert.match(explain, /^plant\.xlsm, sheets Stock, Order\nOverview of the workbook: 2 sheets\n/);
  assert.match(explain, /\n\nplant\.xlsm, macro Purchasing\.CreateOrder, lines 1-9\nMacro Purchasing\.CreateOrder /);
});

test("read() opens the module beside it by itself", async () => {
  const { markdown } = await read(files.get("letter.docx"), "letter.docx");
  assert.match(markdown, /^# Inspection of the valve room/);
});

test("a fault is told in words, and the next file is read all the same", async () => {
  const failed = (bytes, name, options) => reader.read(bytes, name, options).then(() => assert.fail("it was read"), (error) => error);
  const broken = await failed(files.get("service.pdf").slice(0, 60), "service.pdf");
  assert.ok(broken instanceof DocTwillError);
  assert.equal(broken.kind, "invalid");
  const large = await failed(files.get("parts.csv"), "parts.csv", { maxInputBytes: 8 });
  assert.deepEqual([large.kind, large.limit], ["limit", "max_input_bytes"]);
  for (const name of ["parts.csv", "plant.xlsm"]) assert.equal((await failed(files.get(name), name, { maxChars: 0 })).kind, "option");
  const folder = await failed(new Uint8Array([0x50, 0x4b, 5, 6, ...new Array(18).fill(0)]), "empty.zip");
  assert.equal(folder.kind, "unsupported");
  assert.match((await reader.read(files.get("pump.txt"), "pump.txt")).markdown, /shaft seal/);
});

test("where there is no room, that is what is said", async () => {
  const real = WebAssembly.instantiate;
  const without = async (message, kind) => {
    WebAssembly.instantiate = async () => {
      throw new RangeError(message);
    };
    try {
      await assert.rejects(reader.read(files.get("pump.txt"), "pump.txt"), { name: "DocTwillError", kind });
    } finally {
      WebAssembly.instantiate = real;
    }
  };
  await without("WebAssembly.instantiate(): Out of memory: Cannot allocate Wasm memory for new instance", "memory");
  await without("Maximum call stack size exceeded", "depth");
});

test("of a list the first source that comes is taken, packed or not", async () => {
  const packed = readFileSync(join(dist, "doctwill.wasm.gz"));
  const gzip = `data:application/octet-stream;base64,${packed.toString("base64")}`;
  const told = [];
  const again = await open([new Response("no", { status: 404 }), { gzip }], (loaded) => told.push(loaded));
  assert.equal(told.at(-1), packed.length);
  assert.equal((await again.read(files.get("pump.md"), "pump.md")).format, "md");
  await assert.rejects(open(new Response("no", { status: 404 })), { kind: "load" });
});
