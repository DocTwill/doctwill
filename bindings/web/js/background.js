// Reads files in a worker. A read that takes too long can be stopped, and the next one has a new worker.
//
//   import { Background } from "./background.js";
//   const reader = new Background(new URL("./doctwill.wasm", import.meta.url));
//   const { markdown } = await reader.read(file, "report.pdf", {}, { signal });
import { DocTwillError } from "./doctwill.js";

export class Background {
  #source;
  #module;
  #worker;
  #asked = new Map();
  #count = 0;

  /** `source` is what `open()` takes. Nothing is loaded before the first read or `ready()`. */
  constructor(source, { progress } = {}) {
    this.#source = source;
    this.progress = progress;
  }

  /** Loads and compiles the module, once for all reads. */
  async ready() {
    if (!this.#module) await this.#ask("load", { source: this.#source });
  }

  /** As `Reader.read`, with the milliseconds that it took. `signal` ends it. */
  async read(bytes, name, options, { signal } = {}) {
    signal?.throwIfAborted();
    const stop = () => this.stop(signal.reason);
    signal?.addEventListener("abort", stop, { once: true });
    try {
      await this.ready();
      return await this.#ask(++this.#count, { bytes, name, options });
    } finally {
      signal?.removeEventListener("abort", stop);
    }
  }

  /** Ends everything that is under way. The module stays, if it is there. */
  stop(reason = new DOMException("The read was stopped.", "AbortError")) {
    this.#worker?.terminate();
    this.#worker = undefined;
    const asked = [...this.#asked.values()];
    this.#asked.clear();
    for (const { reject } of asked) reject(reason);
  }

  #ask(id, message) {
    const known = this.#asked.get(id);
    if (known) return known.promise;
    const asked = {};
    asked.promise = new Promise((resolve, reject) => Object.assign(asked, { resolve, reject }));
    this.#asked.set(id, asked);
    this.#worker ??= this.#start();
    this.#worker.postMessage({ id, ...message });
    return asked.promise;
  }

  #start() {
    const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    let there = false;
    worker.onmessage = ({ data: { id, loaded, size, module, answer, failed } }) => {
      there = true;
      if (loaded) return this.progress?.(loaded, size);
      if (module) {
        this.#module = module;
        id = "load";
      }
      const asked = this.#asked.get(id);
      this.#asked.delete(id);
      if (failed) asked?.reject(new DocTwillError(failed.message, failed.kind, failed.limit));
      else asked?.resolve(answer);
    };
    worker.onerror = (event) => {
      event.preventDefault?.();
      const [words, kind] = there ? ["The reader stopped at a fault of its own.", "internal"] : ["Its script did not come. Is there a connection?", "load"];
      this.stop(new DocTwillError(words, kind));
    };
    // A worker after the first one gets the module from the page.
    if (this.#module) worker.postMessage({ source: this.#module });
    return worker;
  }
}
