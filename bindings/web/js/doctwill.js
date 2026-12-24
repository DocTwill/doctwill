// DocTwill as WebAssembly. In Node, node.js stands before this file.
//
//   import { read } from "./doctwill.js";
//   const { markdown, passages, warnings } = await read(bytes, "report.pdf");
//
// Nothing leaves the place where this runs: the module asks its surroundings for a clock and for random
// numbers, and has no way to a file or to a connection. A read keeps its thread busy until it ends, so a
// page does it in a worker (background.js), which can be stopped.

/**
 * What went wrong. `kind` is `unsupported`, `invalid`, `limit`, `option` or `io` for what the reader says of
 * a file, `memory` or `depth` where the browser gives too little room for it, `internal` for a fault of
 * the reader, and `load` where the reader itself did not come.
 */
export class DocTwillError extends Error {
  constructor(message, kind, limit) {
    super(message);
    this.name = "DocTwillError";
    this.kind = kind;
    if (limit) this.limit = limit;
  }
}

const BESIDE = new URL("./doctwill.wasm", import.meta.url);
let beside;

/** Reads one file with the module that lies beside this script, which is opened once. As `Reader.read`. */
export async function read(bytes, name, options) {
  beside ??= open();
  // A failed load is no reason to refuse the next file.
  beside.catch(() => (beside = undefined));
  return (await beside).read(bytes, name, options);
}

/**
 * Opens the module from its address, a response, its bytes, or a `WebAssembly.Module`. It can also lie
 * there packed, as `{ brotli: ADDRESS, gzip: ADDRESS }`: the browser takes the first that it can unpack.
 * Of a list, the next one is tried where one does not come. `progress(loaded, size)` is told how many
 * bytes have come and, unless the server packs them on the way, how many there are.
 */
export async function open(source = BESIDE, progress) {
  if (Array.isArray(source)) {
    const [first, ...others] = source;
    return others.length ? open(first, progress).catch(() => open(others, progress)) : open(first, progress);
  }
  if (source instanceof WebAssembly.Module) return new Reader(source);
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) return new Reader(await WebAssembly.compile(source));
  let unpack;
  if (source.brotli || source.gzip) {
    const [kind, stream] = packed(source);
    unpack = stream;
    source = source[kind];
  }
  const response = source instanceof Response ? source : await fetch(source);
  if (!response.ok) throw new DocTwillError(`The server answered with ${response.status}.`, "load");
  const size = response.headers.has("Content-Encoding") ? undefined : Number(response.headers.get("Content-Length")) || undefined;
  if (!unpack && response.headers.get("Content-Type")?.startsWith("application/wasm")) {
    // Straight from the server, so that the browser can keep its own code of the module for the next visit.
    if (progress) counted(response.clone().body, progress, size).pipeTo(new WritableStream()).catch(() => {});
    return new Reader(await WebAssembly.compileStreaming(response));
  }
  let body = counted(response.body, progress, size);
  if (unpack) body = body.pipeThrough(unpack);
  return new Reader(await WebAssembly.compileStreaming(new Response(body, { headers: { "Content-Type": "application/wasm" } })));
}

function counted(body, progress, size) {
  let loaded = 0;
  const transform = (piece, next) => {
    loaded += piece.byteLength;
    progress?.(loaded, size);
    next.enqueue(piece);
  };
  return body.pipeThrough(new TransformStream({ transform }));
}

function packed(source) {
  for (const kind of ["brotli", "gzip"]) {
    try {
      if (source[kind]) return [kind, new DecompressionStream(kind)];
    } catch {
      // This browser does not know the packing.
    }
  }
  throw new DocTwillError("This browser cannot unpack the reader. A newer one can.", "load");
}

export class Reader {
  /** The compiled module. It can be sent to a worker. */
  module;

  constructor(module) {
    this.module = module;
  }

  /**
   * Reads one file, given as bytes or as a `Blob`. `outputs` names what is wanted: "explain", "markdown",
   * "passages", "json". `explain` is the text of `doctwill FILE --explain`, and the JSON is text, as
   * `doctwill FILE --to json` writes it.
   */
  async read(bytes, name = "document", { outputs = ["markdown", "passages"], ...options } = {}) {
    if (bytes instanceof Blob) bytes = await bytes.arrayBuffer();
    // Each file has a module of its own: its memory is free again afterwards, and a fault ends with it.
    const said = [];
    const system = {};
    const settings = { ...options };
    for (const output of ["markdown", "passages", "json", "explain"]) settings[output] = outputs.includes(output);
    try {
      const instance = await WebAssembly.instantiate(this.module, surroundings(this.module, system, said));
      const door = (system.exports = instance.exports);
      door._initialize?.();
      const encoder = new TextEncoder();
      const given = [encoder.encode(name), new Uint8Array(bytes.buffer ?? bytes, bytes.byteOffset ?? 0, bytes.byteLength), encoder.encode(JSON.stringify(settings))];
      const places = given.map((part) => {
        const at = door.doctwill_room(part.length) >>> 0;
        if (at === 0) throw new DocTwillError(MEMORY, "memory");
        // The memory can move while it grows, so its view is made anew.
        new Uint8Array(door.memory.buffer, at, part.length).set(part);
        return [at, part.length];
      });
      const refused = door.doctwill_read(...places.flat());
      const part = (number) =>
        new TextDecoder().decode(new Uint8Array(door.memory.buffer, door.doctwill_part(number) >>> 0, door.doctwill_size(number) >>> 0));
      const facts = JSON.parse(part(3));
      if (refused) throw new DocTwillError(facts.error, facts.kind, facts.limit);
      const answer = { ...facts, memory: door.memory.buffer.byteLength };
      if (settings.markdown) answer.markdown = part(0);
      if (settings.passages) answer.passages = JSON.parse(part(1));
      if (settings.json) answer.json = part(2);
      if (settings.explain) answer.explain = part(4);
      return answer;
    } catch (error) {
      throw named(error, said.join(""));
    }
  }
}

const MEMORY = "This file needs more memory than a browser gives to one page.";

/** Says in words why the module stopped. */
function named(error, said) {
  if (error instanceof DocTwillError) return error;
  // Rust says so before it stops. A browser says it where even an empty module or a long text finds no room.
  if (/memory allocation of \d+ bytes failed/.test(said) || /memory|allocation|string length/i.test(error?.message)) {
    return new DocTwillError(MEMORY, "memory");
  }
  // V8 and Safari raise a RangeError, Firefox an InternalError.
  if (error instanceof RangeError || error?.name === "InternalError" || /call stack|recursion/i.test(error?.message)) {
    return new DocTwillError("The parts of this file are nested deeper than a browser can follow.", "depth");
  }
  const reason = new DocTwillError("The reader stopped at a fault of its own.", "internal");
  reason.cause = error;
  reason.said = said;
  return reason;
}

/** The little that the module asks for. Every other wish is refused as something that is not there. */
function surroundings(module, system, said) {
  const view = () => new DataView(system.exports.memory.buffer);
  const NOT_OPEN = 8;
  const NOT_THERE = 52;
  const known = {
    clock_time_get(clock, _precision, at) {
      const now = clock === 0 ? Date.now() : performance.now();
      view().setBigUint64(at >>> 0, BigInt(Math.round(now * 1e6)), true);
      return 0;
    },
    random_get(at, size) {
      const room = new Uint8Array(system.exports.memory.buffer, at >>> 0, size >>> 0);
      // The system gives at most so many at once.
      for (let i = 0; i < room.length; i += 65536) crypto.getRandomValues(room.subarray(i, i + 65536));
      return 0;
    },
    environ_sizes_get(count, size) {
      view().setUint32(count >>> 0, 0, true);
      view().setUint32(size >>> 0, 0, true);
      return 0;
    },
    environ_get: () => 0,
    // Only what the module says before it stops comes this way.
    fd_write(_to, parts, count, written) {
      let total = 0;
      for (let i = 0; i < count; i++) {
        const at = view().getUint32((parts >>> 0) + 8 * i, true);
        const size = view().getUint32((parts >>> 0) + 8 * i + 4, true);
        if (said.length < 100) said.push(new TextDecoder().decode(new Uint8Array(system.exports.memory.buffer, at, size).slice()));
        total += size;
      }
      view().setUint32(written >>> 0, total, true);
      return 0;
    },
    fd_prestat_get: () => NOT_OPEN,
    sched_yield: () => 0,
    proc_exit(code) {
      throw new Error(`the module ended with ${code}`);
    },
  };
  const imports = {};
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    // A tag marks the faults that the module catches itself.
    (imports[from] ??= {})[name] = kind === "tag" ? new WebAssembly.Tag({ parameters: ["i32"] }) : (known[name] ?? (() => NOT_THERE));
  }
  return imports;
}
