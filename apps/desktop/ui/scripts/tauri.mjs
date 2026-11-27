// Runs the Tauri CLI against ../src-tauri, so `npm run tauri dev` works from
// this folder. The CLI only searches below the current directory by itself.

import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { run } from "@tauri-apps/cli";

const here = dirname(fileURLToPath(import.meta.url));
process.env.TAURI_APP_PATH ??= resolve(here, "../../src-tauri");
await run(process.argv.slice(2), "tauri");
