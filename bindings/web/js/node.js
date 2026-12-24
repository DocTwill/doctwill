// DocTwill in Node: the same as doctwill.js, but a module that lies on the disk is read from there.
//
//   import { read } from "doctwill-web";
//   const { markdown } = await read(await readFile("report.pdf"), "report.pdf");
import { readFile } from "node:fs/promises";
import { open as opened } from "./doctwill.js";

export { DocTwillError, Reader } from "./doctwill.js";

const BESIDE = new URL("./doctwill.wasm", import.meta.url);
let beside;

/** As `open()` of doctwill.js. An address can be a `file:` URL. */
export async function open(source = BESIDE, progress) {
  const onDisk = source instanceof URL && source.protocol === "file:";
  return opened(onDisk ? await readFile(source) : source, progress);
}

/** Reads one file with the module that lies beside this script, which is opened once. */
export async function read(bytes, name, options) {
  return (await (beside ??= open())).read(bytes, name, options);
}
