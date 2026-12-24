export type Output = "explain" | "markdown" | "passages" | "json";

export interface Options {
  /** What is wanted. Markdown and passages by default. */
  outputs?: Output[];
  /** The most characters of a passage, 1200 by default. */
  maxChars?: number;
  /** The encoding of a text file, where its own signs mislead. */
  encoding?: string;
  /** Limits in bytes. Those of the library hold by default: 64 MiB, 512 MiB unpacked, 128 MiB of text. */
  maxInputBytes?: number;
  maxArchiveBytes?: number;
  maxOutputBytes?: number;
}

export interface Passage {
  /** Where it stands, in words: `report.pdf, pages 3-4`. */
  cite: string;
  /** For a workbook: rows of cells, formulas and macros in words, or prose. */
  kind?: "data" | "program" | "prose";
  headings: string[];
  /** What to show and to cite. */
  text: string;
  /** What to embed. */
  indexText: string;
  /** The place as data, one entry for each part of the passage. */
  evidence: Record<string, unknown>[];
}

export interface Answer {
  format: string;
  sha256: string;
  warnings: string[];
  markdown?: string;
  passages?: Passage[];
  /** The whole document as JSON text, as `doctwill FILE --to json` writes it. */
  json?: string;
  /** The text of `doctwill FILE --explain`: each passage once, with its place on the line above it. */
  explain?: string;
  /** The memory that the module had at the end, in bytes. */
  memory: number;
}

export type Kind = "unsupported" | "invalid" | "limit" | "option" | "io" | "memory" | "depth" | "internal" | "load";

export class DocTwillError extends Error {
  kind: Kind;
  /** For `limit`: which one, as `max_input_bytes`. */
  limit?: string;
}

type Address = string | URL;
export type Source = Address | Response | ArrayBuffer | ArrayBufferView | WebAssembly.Module | { brotli?: Address; gzip?: Address };
export type Progress = (loaded: number, size?: number) => void;

/** The module beside the script is opened where no source is named. In Node a source can be a `file:` URL. */
export function open(source?: Source | Source[], progress?: Progress): Promise<Reader>;

/** Reads one file with the module beside the script, which is opened once. */
export function read(bytes: Blob | ArrayBuffer | ArrayBufferView, name?: string, options?: Options): Promise<Answer>;

export class Reader {
  constructor(module: WebAssembly.Module);
  readonly module: WebAssembly.Module;
  read(bytes: Blob | ArrayBuffer | ArrayBufferView, name?: string, options?: Options): Promise<Answer>;
}
