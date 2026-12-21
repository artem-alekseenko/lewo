import fs from "node:fs";
import path from "node:path";
import { PLAN_MAX_SOURCE_FILE_BYTES } from "./bounds.js";
import { verifyNewSpeckitPlan } from "./compatibility.js";
import { assertValidSourcePlanLocator } from "./locator.js";

function readSource(root: string, locator: string): Buffer {
  assertValidSourcePlanLocator(locator);
  let file = root;
  for (const segment of locator.split("/")) {
    file = path.join(file, segment);
    if (fs.lstatSync(file).isSymbolicLink()) throw new Error("redirect");
  }
  const before = fs.lstatSync(file, { bigint: true });
  if (!before.isFile()) throw new Error("non-file");
  const { O_RDONLY, O_NOFOLLOW, O_NONBLOCK } = fs.constants;
  const fd = fs.openSync(file, O_RDONLY | O_NOFOLLOW | O_NONBLOCK);
  try {
    const start = fs.fstatSync(fd, { bigint: true });
    if (!start.isFile() || start.ino !== before.ino || start.dev !== before.dev) throw new Error("changed");
    const bytes = Buffer.allocUnsafe(Math.min(Number(start.size), PLAN_MAX_SOURCE_FILE_BYTES) + 1);
    let used = 0;
    while (used < bytes.length) {
      const read = fs.readSync(fd, bytes, used, bytes.length - used, null);
      if (!read) break;
      used += read;
    }
    const end = fs.fstatSync(fd, { bigint: true });
    if (start.ctimeNs !== end.ctimeNs || used !== Math.min(Number(end.size), PLAN_MAX_SOURCE_FILE_BYTES + 1)) {
      throw new Error("changed");
    }
    return bytes.subarray(0, used);
  } finally {
    fs.closeSync(fd);
  }
}

export function main(root: string, args: string[], fail: (code: string, message: string) => void) {
  const [locator, option] = args;
  if (!locator || locator.startsWith("-") || args.length > 2 || (option !== undefined && option !== "--json")) {
    return fail("usage", "Usage: scripts/speckit-check-plan repository-relative-file [--json]");
  }
  let bytes: Buffer;
  try {
    bytes = readSource(root, locator);
  } catch {
    return fail("input_error", "Expected a readable regular repository file without symlinks or traversal");
  }
  const result = verifyNewSpeckitPlan(bytes, locator);
  if (option) console.log(JSON.stringify(result));
  else {
    console.log(result.status, locator, result.sha256 ?? "(no digest)", "tasks", result.taskCount ?? "unknown");
    for (const { line, task, severity, code, message, dependency, validation } of result.diagnostics) {
      const detail = JSON.stringify([task, dependency, validation, message].filter(Boolean))
        .replace(/[\u007f-\u009f\u2028-\u202e\u2066-\u2069]/g, "?");
      console.log(line ?? "document", severity, code, detail);
    }
    if (result.omitted) console.log("Omitted findings", result.omitted);
    console.log("Structural check only. No Git binding, execution permission, semantic approval or validation run.");
  }
  process.exitCode = result.status === "PASS" ? 0 : 1;
}
