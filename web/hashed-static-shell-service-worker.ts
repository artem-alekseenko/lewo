/**
 * First-party Vite plugin that serves/emits the T229 worker at `/sw.js`.
 *
 * A content-hashed `/assets/*` script URL would default-scope the worker
 * to `/assets/`, so the application page at `/` would not be controlled.
 * This plugin compiles `src/service-worker/sw.ts` as its own ES module
 * and never imports it into the page bundle (ADR-0005, T230).
 */
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { transformWithOxc, type Plugin } from "vite";
import {
  HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME,
  HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
} from "./src/app/register_service_worker";

function hashedStaticShellServiceWorkerSourcePath(): string {
  const meta = import.meta.url;
  const root = meta.startsWith("file:")
    ? dirname(fileURLToPath(meta))
    : process.cwd();
  return join(root, "src/service-worker/sw.ts");
}

export async function compileHashedStaticShellServiceWorker(): Promise<string> {
  const sourcePath = hashedStaticShellServiceWorkerSourcePath();
  const source = await readFile(sourcePath, "utf8");
  const transformed = await transformWithOxc(source, sourcePath, {
    lang: "ts",
  });
  if (typeof transformed.code !== "string" || transformed.code.length === 0) {
    throw new Error(
      "hashed static shell service worker compile produced no code",
    );
  }
  return transformed.code;
}

export function hashedStaticShellServiceWorkerPlugin(): Plugin {
  let emitCompiledWorker = false;
  return {
    name: "hashed-static-shell-service-worker",
    configResolved(config) {
      emitCompiledWorker = config.command === "build";
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const requestPath =
          req.url === undefined ? "" : req.url.split("?")[0] ?? "";
        if (requestPath !== HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH) {
          next();
          return;
        }
        void compileHashedStaticShellServiceWorker()
          .then((code) => {
            res.statusCode = 200;
            res.setHeader("Content-Type", "text/javascript; charset=utf-8");
            res.setHeader("Cache-Control", "no-store");
            res.end(code);
          })
          .catch(next);
      });
    },
    async generateBundle() {
      if (!emitCompiledWorker) {
        return;
      }
      const code = await compileHashedStaticShellServiceWorker();
      this.emitFile({
        type: "asset",
        fileName: HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME,
        source: code,
      });
    },
  };
}
