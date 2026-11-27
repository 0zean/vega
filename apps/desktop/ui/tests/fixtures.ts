// Reads the IPC payload fixtures committed under fixtures/ipc/.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../../../fixtures/ipc/", import.meta.url));

/**
 * A fixture as a fresh ArrayBuffer. Node's Buffers can sit at any offset in
 * a shared pool, which a Float64Array view cannot; a copy starts at 0.
 */
export function readBinary(name: string): ArrayBuffer {
  const bytes = readFileSync(root + name);
  const copy = new Uint8Array(bytes.length);
  copy.set(bytes);
  return copy.buffer;
}

export function readJson<T>(name: string): T {
  return JSON.parse(readFileSync(root + name, "utf8")) as T;
}
