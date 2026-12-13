"use strict";
const { registerHooks } = require("node:module");
const { pathToFileURL } = require("node:url");
const path = require("node:path");
const args = process.argv.slice(2);
const json = args.includes("--json");
function fail(code, message) {
  if (json) console.log(JSON.stringify({ status: "ERROR", code, message }));
  else console.error(message);
  process.exitCode = 2;
}

try {
  // Resolve NodeNext relative .js imports to current TS sources only inside
  // this package. Node strips types in memory. Never consult dist or npx.
  const src = path.resolve(__dirname, "../agent-orchestration/src");
  const base = pathToFileURL(src + path.sep).href;
  registerHooks({
    resolve(name, context, next) {
      if (context.parentURL?.startsWith(base) && name.startsWith(".") && name.endsWith(".js")) {
        const url = new URL(name.slice(0, -3) + ".ts", context.parentURL).href;
        if (url.startsWith(base)) return { url, format: "module-typescript", shortCircuit: true };
      }
      return next(name, context);
    },
  });
  const { main } = require(path.join(src, "plan/compatibility-cli.ts"));
  main(path.resolve(__dirname, ".."), args, fail);
} catch {
  fail("implementation_error", "Check the pinned Node version, gate sources and agent-orchestration dependencies");
}
