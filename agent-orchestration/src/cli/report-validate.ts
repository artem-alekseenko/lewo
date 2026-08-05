/**
 * Local runtime validation CLI (TA006).
 *
 * Thin adapter around production validateImplementationReport /
 * validateReviewResult. Does not implement ArtifactStore.
 *
 * Usage:
 *   report:validate implementation --input <json> --artifact-map <json>
 *   report:validate review --input <json> --artifact-map <json>
 *
 * Exit codes:
 *   0  validation succeeded
 *   1  validation rejected (typed WorkflowFailureCode)
 *   2  CLI usage / config / decode error
 */

import fs from "node:fs/promises";
import path from "node:path";
import { DecodeError } from "../decode/errors.js";
import {
  decodeValidateImplementationReportInput,
  decodeValidateReviewResultInput,
} from "../decode/validate-input.js";
import { ReportValidationRejection } from "../validate/errors.js";
import { validateImplementationReport } from "../validate/implementation-report.js";
import { validateReviewResult } from "../validate/review-result.js";
import {
  createLocalMappedArtifactReader,
  decodeLocalArtifactMap,
  LocalArtifactResolverError,
} from "./local-artifact-reader.js";

type CliFailureKind = "cli_error" | "validation_rejection";

function printSuccess(result: unknown): void {
  process.stdout.write(
    `${JSON.stringify({ ok: true, result }, null, 2)}\n`,
  );
}

function printFailure(
  kind: CliFailureKind,
  message: string,
  code?: string,
): void {
  const body: Record<string, unknown> = {
    ok: false,
    kind,
    message: boundMessage(message),
  };
  if (code !== undefined) {
    body.code = code;
  }
  process.stderr.write(`${JSON.stringify(body, null, 2)}\n`);
}

function boundMessage(message: string): string {
  const max = 512;
  if (message.length <= max) {
    return message;
  }
  return `${message.slice(0, max)}…`;
}

function usage(): never {
  printFailure(
    "cli_error",
    `usage:
  report:validate implementation --input <path> --artifact-map <path>
  report:validate review --input <path> --artifact-map <path>`,
  );
  process.exit(2);
}

function parseFlags(argv: string[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === undefined || !token.startsWith("--")) {
      continue;
    }
    const key = token.slice(2);
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for --${key}`);
    }
    out[key] = value;
    i += 1;
  }
  return out;
}

async function readJson(filePath: string): Promise<unknown> {
  const abs = path.resolve(filePath);
  const text = await fs.readFile(abs, "utf8");
  return JSON.parse(text) as unknown;
}

async function main(argv: string[]): Promise<void> {
  const mode = argv[0];
  if (mode !== "implementation" && mode !== "review") {
    usage();
  }
  const flags = parseFlags(argv.slice(1));
  if (!("input" in flags) || !("artifact-map" in flags)) {
    usage();
  }

  const inputJson = await readJson(flags.input!);
  const mapJson = await readJson(flags["artifact-map"]!);
  const map = decodeLocalArtifactMap(mapJson);
  const rootDirectory = path.isAbsolute(map.rootDirectory)
    ? map.rootDirectory
    : path.resolve(path.dirname(path.resolve(flags["artifact-map"]!)), map.rootDirectory);
  const reader = createLocalMappedArtifactReader({
    rootDirectory,
    mappings: map.mappings,
  });

  if (mode === "implementation") {
    const input = decodeValidateImplementationReportInput(inputJson);
    const result = await validateImplementationReport(input, reader);
    printSuccess({
      status: result.status,
      executionScopeKey: result.executionScopeKey,
      taskKey: result.taskKey,
      reportTaskId: result.reportTaskId,
      report: result.report,
      validatedTreeRevision: result.validatedTreeRevision,
      reviewerEvidenceSet: result.reviewerEvidenceSet,
      policyVersion: result.policyVersion,
      schemaVersion: result.schemaVersion,
      ...(result.status === "blocked"
        ? { declaredExternalBlockCodes: result.declaredExternalBlockCodes }
        : {}),
    });
    return;
  }

  const input = decodeValidateReviewResultInput(inputJson);
  const result = await validateReviewResult(input, reader);
  printSuccess({
    verdict: result.verdict,
    review: result.review,
    executionScopeKey: result.executionScopeKey,
    reviewedEvidenceSetDigest: result.reviewedEvidenceSetDigest,
    reviewedImplementationReport: result.reviewedImplementationReport,
    reviewedTreeRevision: result.reviewedTreeRevision,
    policyVersion: result.policyVersion,
    schemaVersion: result.schemaVersion,
    blockingFindingCount: result.blockingFindingCount,
  });
}

main(process.argv.slice(2)).catch((err: unknown) => {
  if (err instanceof ReportValidationRejection) {
    printFailure("validation_rejection", err.message, err.code);
    process.exitCode = 1;
    return;
  }
  if (err instanceof LocalArtifactResolverError) {
    printFailure("cli_error", err.message);
    process.exitCode = 2;
    return;
  }
  if (err instanceof DecodeError) {
    printFailure("cli_error", err.message);
    process.exitCode = 2;
    return;
  }
  if (err instanceof SyntaxError) {
    printFailure("cli_error", "malformed JSON input");
    process.exitCode = 2;
    return;
  }
  const message = err instanceof Error ? err.message : "unknown CLI error";
  printFailure("cli_error", message);
  process.exitCode = 2;
});
