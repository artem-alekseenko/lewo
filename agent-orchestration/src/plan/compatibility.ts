import { sha256HexDigest } from "../validate/hash.js";
import { collectPlanDeclaredCheckFailures } from "../workspace/task-named-commands-authority.js";
import { PLAN_MAX_SOURCE_FILE_BYTES, PLAN_MAX_COMPACT_MANIFEST_BYTES } from "./bounds.js";
import { canonicalizeTrustedPlanSnapshotBody, digestTaskDefinitionV1 } from "./canonicalize.js";
import { inspectSource, inspectStructure, type Location, type Report } from "./compatibility-source.js";
import { isPlanAuthorityError } from "./errors.js";
import { assertValidSourcePlanLocator } from "./locator.js";
import { parseSpeckitTasksMarkdown, type ParsedSpeckitTask } from "./parse-speckit.js";
import { ORDINARY_CHECKS_VERIFICATION_AUTHORITY as verificationAuthority } from "./verification-authority.js";

export const policy = "lewo/speckit-compatibility/v1";
type Layer = "input" | "coverage" | "parser" | "admission" | "structure";
interface Finding extends Location {
  layer: Layer;
  code: string;
  severity: "error" | "warning";
  message: string;
}
export interface CompatibilityResult {
  policy: typeof policy;
  status: "PASS" | "FAIL";
  mode: "working-tree";
  locator: string | null;
  sha256: string | null;
  verificationAuthority: typeof verificationAuthority;
  taskCount: number | null;
  layers: Record<Layer, "passed" | "failed" | "not_run">;
  diagnostics: Finding[];
  omitted: number;
  trustedGitBinding: false;
  executionAuthorized: false;
  semanticCompletenessEstablished: false;
  validationPassedEstablished: false;
}

export function verifyNewSpeckitPlan(bytes: Uint8Array, locator: string): CompatibilityResult {
  const result: CompatibilityResult = {
    policy, status: "FAIL", mode: "working-tree", locator: null, sha256: null,
    verificationAuthority, taskCount: null,
    layers: { input: "passed", coverage: "not_run", parser: "not_run", admission: "not_run", structure: "not_run" },
    diagnostics: [], omitted: 0, trustedGitBinding: false, executionAuthorized: false,
    semanticCompletenessEstablished: false, validationPassedEstablished: false,
  };
  const { layers, diagnostics } = result;
  function reporter(layer: Layer): Report {
    layers[layer] = "passed";
    let count = 0;
    return (code, message, at) => {
      const severity = code === "forward_same_phase_dependency" ? "warning" : "error";
      if (severity === "error") layers[layer] = "failed";
      if (++count > 64) result.omitted++;
      else diagnostics.push({ layer, severity, code, message: message.slice(0, 512), ...at });
    };
  }
  const input = reporter("input");
  try {
    assertValidSourcePlanLocator(locator);
    result.locator = locator;
  } catch (error) {
    if (!isPlanAuthorityError(error)) throw error;
    input(error.code, error.message, {});
    return result;
  }
  if (bytes.byteLength > PLAN_MAX_SOURCE_FILE_BYTES) {
    input("plan_file_too_large", "Source exceeds the byte limit", {});
    return result;
  }
  result.sha256 = sha256HexDigest(bytes);
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch (error) {
    if (!(error instanceof TypeError)) throw error;
    input("plan_invalid_utf8", "Expected strict UTF-8", {});
    return result;
  }
  if (/^\uFEFF|\r(?!\n)|[\v\f\u0085\u2028\u2029]/.test(text)) {
    input("unsupported_encoding", "Use UTF-8 without BOM and LF or CRLF", {});
  }
  const parser = reporter("parser");
  let tasks: readonly ParsedSpeckitTask[] | undefined;
  try {
    tasks = parseSpeckitTasksMarkdown(text).tasks;
    result.taskCount = tasks.length;
  } catch (error) {
    if (!isPlanAuthorityError(error)) throw error;
    parser(error.code, error.message, {});
  }
  const lines = inspectSource(text, tasks, reporter("coverage"));
  if (tasks) {
    const admission = reporter("admission");
    for (const { sourceTaskId: task, notes } of collectPlanDeclaredCheckFailures({
      definitions: tasks.map(t => t.canonical), repositoryKey: "lewo", verificationAuthority,
    })) {
      const line = lines.get(task);
      admission("declared_check_failure", notes, { task, ...(line === undefined ? {} : { line }) });
    }
    const structure = reporter("structure");
    inspectStructure(tasks, lines, structure);
    // Measure the canonical body with an empty revision field plus the longest
    // supported hex revision width. No invented commit or plan digest.
    const body = canonicalizeTrustedPlanSnapshotBody({
      sourceRepositoryKey: "lewo", sourcePlanLocator: locator, planSourceRevision: "",
      verificationAuthority,
      tasks: tasks.map(({ taskKey, canonical, dependsOn, ordinal, phaseKey }) => ({
        taskKey, definitionDigest: digestTaskDefinitionV1(canonical), dependsOn, ordinal, phaseKey,
      })),
    });
    if (Buffer.byteLength(body) + 64 > PLAN_MAX_COMPACT_MANIFEST_BYTES) {
      structure("plan_bounds_exceeded", "Compact manifest exceeds budget with 64 revision bytes reserved", {});
    }
  }
  diagnostics.sort((a, b) => (a.line ?? 0) - (b.line ?? 0) ||
    (a.code < b.code ? -1 : a.code > b.code ? 1 : 0));
  if (Object.values(layers).every(value => value === "passed")) result.status = "PASS";
  return result;
}
