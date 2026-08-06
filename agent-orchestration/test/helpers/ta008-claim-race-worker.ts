/**
 * Cross-process claim race worker for TA008.
 *
 * Synchronizes on a go-file, then attempts one exclusive physical-attempt claim
 * against a shared storage root / attempt key.
 *
 * argv: <executorAttemptsRoot> <executionScopeKey> <idempotencyKey> <canonicalInputDigest> <goFile> <resultFile>
 */
import fs from "node:fs";
import { FilesystemExecutorAttemptJournal } from "../../src/executor/attempt-journal.js";
import { brandActivityInputDigest } from "../../src/decode/digests.js";
import { decodeExecutionScopeKey } from "../../src/decode/artifacts.js";
import { OrchestrationBoundaryError } from "../../src/storage/errors.js";

async function waitForGo(goFile: string): Promise<void> {
  const deadline = Date.now() + 15_000;
  while (!fs.existsSync(goFile)) {
    if (Date.now() > deadline) {
      throw new Error("timed out waiting for go file");
    }
    await new Promise((r) => setTimeout(r, 5));
  }
}

async function main(): Promise<void> {
  const [
    executorAttemptsRoot,
    scopeRaw,
    idempotencyKey,
    digestRaw,
    goFile,
    resultFile,
  ] = process.argv.slice(2);
  if (
    executorAttemptsRoot === undefined ||
    scopeRaw === undefined ||
    idempotencyKey === undefined ||
    digestRaw === undefined ||
    goFile === undefined ||
    resultFile === undefined
  ) {
    throw new Error("missing argv");
  }

  const journal = new FilesystemExecutorAttemptJournal(executorAttemptsRoot);
  const executionScopeKey = decodeExecutionScopeKey(scopeRaw);
  const canonicalInputDigest = brandActivityInputDigest(
    digestRaw as `sha256:${string}`,
  );

  // Signal ready, then wait for synchronized start.
  fs.writeFileSync(`${resultFile}.ready`, `${process.pid}\n`, "utf8");
  await waitForGo(goFile);

  try {
    journal.claimPhysicalAttempt({
      executionScopeKey,
      idempotencyKey,
      canonicalInputDigest,
    });
    fs.writeFileSync(
      resultFile,
      `${JSON.stringify({ ok: true, pid: process.pid })}\n`,
      "utf8",
    );
  } catch (error) {
    const message =
      error instanceof Error ? error.message : "unknown claim failure";
    const code =
      error instanceof OrchestrationBoundaryError ? error.code : "unknown";
    fs.writeFileSync(
      resultFile,
      `${JSON.stringify({ ok: false, pid: process.pid, code, message })}\n`,
      "utf8",
    );
    process.exitCode = 2;
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
