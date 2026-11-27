// Reads the IPC payload fixtures committed under fixtures/ipc/.

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

// From the URL string, not a URL object: under jsdom the global URL is
// jsdom's, which Node's fileURLToPath does not accept.
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../../../fixtures/ipc");

/**
 * A fixture as a fresh ArrayBuffer. Node's Buffers can sit at any offset in
 * a shared pool, which a Float64Array view cannot; a copy starts at 0.
 */
export function readBinary(name: string): ArrayBuffer {
  const bytes = readFileSync(join(root, name));
  const copy = new Uint8Array(bytes.length);
  copy.set(bytes);
  return copy.buffer;
}

export function readJson<T>(name: string): T {
  return JSON.parse(readFileSync(join(root, name), "utf8")) as T;
}
