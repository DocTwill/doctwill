// The worker of background.js. It loads the module, unless the page has it already, and reads one file
// after the other, so that the page stays quick.
import { open } from "./doctwill.js";

let reader;
let turn = Promise.resolve();

self.onmessage = ({ data }) => {
  turn = turn.then(() => work(data));
};

async function work({ source, id, bytes, name, options }) {
  try {
    if (source) {
      reader = await open(source, (loaded, size) => self.postMessage({ loaded, size }));
      self.postMessage({ module: reader.module });
      return;
    }
    const started = performance.now();
    const answer = await reader.read(bytes, name, options);
    self.postMessage({ id, answer: { ...answer, milliseconds: performance.now() - started } });
  } catch ({ message, kind = source ? "load" : "internal", limit }) {
    self.postMessage({ id, failed: { message, kind, limit } });
  }
}
