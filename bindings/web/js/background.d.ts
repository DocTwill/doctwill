import type { Answer, Options, Progress, Source } from "./doctwill.js";

/** Reads in a worker, which starts with the first read. */
export class Background {
  /** Addresses, not URL objects: the source is sent to the worker. */
  constructor(source: Exclude<Source, URL | Response> | Source[], options?: { progress?: Progress });
  progress?: Progress;
  ready(): Promise<void>;
  read(
    bytes: Blob | ArrayBuffer | ArrayBufferView,
    name?: string,
    options?: Options,
    control?: { signal?: AbortSignal },
  ): Promise<Answer & { milliseconds: number }>;
  stop(reason?: unknown): void;
}
