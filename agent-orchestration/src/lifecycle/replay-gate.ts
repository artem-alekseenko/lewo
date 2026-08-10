/**
 * Production replay-gated deployment attestation (TA013.3 / FR-ORCH-036).
 *
 * There is no normal skip_replay escape hatch.
 * Replay MUST use the candidate release Workflow bundle, not /current.
 * Attestation corpus MUST equal the set actually passed to replay.
 */

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { DEPLOY_GATE_ATTESTATION_SCHEMA_VERSION } from "./recovery-model.js";

export type ReplayCorpusKind = "golden" | "live";

export interface ReplayCorpusItem {
  readonly identity: string;
  readonly sha256: string;
  readonly kind: ReplayCorpusKind;
  readonly workflowType: "RunTaskWorkflow" | "CommitTaskWorkflow" | "unknown";
}

export interface DeployGateAttestationV1 {
  readonly schemaVersion: typeof DEPLOY_GATE_ATTESTATION_SCHEMA_VERSION;
  readonly candidateReleaseSha: string;
  readonly candidateWorkflowBundleDigest: string;
  readonly temporalSdkVersion: string;
  readonly corpus: readonly ReplayCorpusItem[];
  readonly historiesReplayed: number;
  readonly goldenCount: number;
  readonly liveCount: number;
  readonly corpusDigest: string;
  readonly result: "pass" | "fail";
  readonly failureReason?: string;
  /** Gate/operation identity — distinct from release SHA; required for PASS. */
  readonly operationId: string;
  readonly createdAtUtc: string;
}

export function digestBytes(bytes: Uint8Array | string): string {
  return createHash("sha256").update(bytes).digest("hex");
}

export function corpusDigestOf(corpus: readonly ReplayCorpusItem[]): string {
  const sorted = [...corpus].sort((a, b) =>
    a.identity < b.identity ? -1 : a.identity > b.identity ? 1 : 0,
  );
  return digestBytes(
    `${JSON.stringify(
      sorted.map((c) => ({
        identity: c.identity,
        sha256: c.sha256,
        kind: c.kind,
        workflowType: c.workflowType,
      })),
    )}\n`,
  );
}

export function buildDeployGateAttestation(input: {
  candidateReleaseSha: string;
  candidateWorkflowBundleDigest: string;
  temporalSdkVersion: string;
  corpus: readonly ReplayCorpusItem[];
  result: "pass" | "fail";
  failureReason?: string;
  operationId: string;
  createdAtUtc?: string;
}): DeployGateAttestationV1 {
  if (!/^[0-9a-f]{7,64}$/.test(input.candidateReleaseSha)) {
    throw new Error("candidateReleaseSha must be hex");
  }
  if (!/^[0-9a-f]{64}$/.test(input.candidateWorkflowBundleDigest)) {
    throw new Error("candidateWorkflowBundleDigest must be sha256 hex");
  }
  if (!input.operationId || input.operationId.length < 8) {
    throw new Error("operationId required (distinct from release SHA)");
  }
  const corpus = [...input.corpus].sort((a, b) =>
    a.identity < b.identity ? -1 : a.identity > b.identity ? 1 : 0,
  );
  const goldenCount = corpus.filter((c) => c.kind === "golden").length;
  const liveCount = corpus.filter((c) => c.kind === "live").length;
  const attestation: DeployGateAttestationV1 = {
    schemaVersion: DEPLOY_GATE_ATTESTATION_SCHEMA_VERSION,
    candidateReleaseSha: input.candidateReleaseSha,
    candidateWorkflowBundleDigest: input.candidateWorkflowBundleDigest,
    temporalSdkVersion: input.temporalSdkVersion,
    corpus,
    historiesReplayed: corpus.length,
    goldenCount,
    liveCount,
    corpusDigest: corpusDigestOf(corpus),
    result: input.result,
    ...(input.failureReason ? { failureReason: input.failureReason } : {}),
    operationId: input.operationId,
    createdAtUtc: input.createdAtUtc ?? new Date().toISOString(),
  };
  return attestation;
}

export function canonicalizeAttestation(
  attestation: DeployGateAttestationV1,
): string {
  return `${JSON.stringify(attestation)}\n`;
}

export function attestationDigest(attestation: DeployGateAttestationV1): string {
  return digestBytes(canonicalizeAttestation(attestation));
}

export type AttestationValidation =
  | { ok: true; attestation: DeployGateAttestationV1 }
  | { ok: false; reason: string };

/**
 * Typed attestation validator — never authorize via grep of "pass".
 */
export function validateDeployGateAttestation(
  raw: unknown,
  expected?: {
    candidateSha?: string;
    workflowBundleDigest?: string;
    corpusDigest?: string;
    historiesReplayed?: number;
    operationId?: string;
    replayedCorpus?: readonly ReplayCorpusItem[];
  },
): AttestationValidation {
  if (!raw || typeof raw !== "object") {
    return { ok: false, reason: "attestation not an object" };
  }
  const a = raw as Partial<DeployGateAttestationV1>;
  if (a.schemaVersion !== DEPLOY_GATE_ATTESTATION_SCHEMA_VERSION) {
    return { ok: false, reason: "unsupported attestation schemaVersion" };
  }
  if (a.result !== "pass" && a.result !== "fail") {
    return { ok: false, reason: "invalid attestation result" };
  }
  if (
    typeof a.candidateReleaseSha !== "string" ||
    !/^[0-9a-f]{7,64}$/.test(a.candidateReleaseSha)
  ) {
    return { ok: false, reason: "invalid candidateReleaseSha" };
  }
  if (
    typeof a.candidateWorkflowBundleDigest !== "string" ||
    !/^[0-9a-f]{64}$/.test(a.candidateWorkflowBundleDigest)
  ) {
    return { ok: false, reason: "invalid candidateWorkflowBundleDigest" };
  }
  if (typeof a.operationId !== "string" || a.operationId.length < 8) {
    return { ok: false, reason: "operationId missing/invalid" };
  }
  if (!Array.isArray(a.corpus)) {
    return { ok: false, reason: "corpus missing" };
  }
  if (typeof a.historiesReplayed !== "number") {
    return { ok: false, reason: "historiesReplayed missing" };
  }
  if (a.historiesReplayed !== a.corpus.length) {
    return {
      ok: false,
      reason: "historiesReplayed does not equal corpus length",
    };
  }
  if (typeof a.corpusDigest !== "string" || !/^[0-9a-f]{64}$/.test(a.corpusDigest)) {
    return { ok: false, reason: "corpusDigest missing/invalid" };
  }
  const recomputed = corpusDigestOf(a.corpus as ReplayCorpusItem[]);
  if (recomputed !== a.corpusDigest) {
    return { ok: false, reason: "corpusDigest mismatch" };
  }
  if (expected?.candidateSha && a.candidateReleaseSha !== expected.candidateSha) {
    return { ok: false, reason: "candidate SHA mismatch" };
  }
  if (
    expected?.workflowBundleDigest &&
    a.candidateWorkflowBundleDigest !== expected.workflowBundleDigest
  ) {
    return { ok: false, reason: "workflow bundle digest mismatch" };
  }
  if (expected?.corpusDigest && a.corpusDigest !== expected.corpusDigest) {
    return { ok: false, reason: "corpus digest mismatch vs expected" };
  }
  if (
    expected?.historiesReplayed !== undefined &&
    a.historiesReplayed !== expected.historiesReplayed
  ) {
    return { ok: false, reason: "history count mismatch vs expected" };
  }
  if (expected?.operationId && a.operationId !== expected.operationId) {
    return { ok: false, reason: "operationId mismatch" };
  }
  if (expected?.replayedCorpus) {
    const expectedDigest = corpusDigestOf(expected.replayedCorpus);
    if (expectedDigest !== a.corpusDigest) {
      return {
        ok: false,
        reason: "attestation corpus does not equal replayed corpus",
      };
    }
    if (expected.replayedCorpus.length !== a.corpus.length) {
      return {
        ok: false,
        reason: "attestation corpus size != replayed corpus size",
      };
    }
  }
  if (a.result !== "pass") {
    return { ok: false, reason: a.failureReason ?? "attestation result is fail" };
  }
  return { ok: true, attestation: a as DeployGateAttestationV1 };
}

/**
 * Conservative live-history selection when a bounded corpus is required:
 * include every open Workflow Execution history plus every closed execution
 * still inside Temporal namespace retention.
 */
export function selectLiveHistoriesForGate(input: {
  openExecutionIds: readonly string[];
  retainedClosedExecutionIds: readonly string[];
  preferAllRetained: boolean;
}): readonly string[] {
  void input.preferAllRetained;
  return [
    ...new Set([
      ...input.openExecutionIds,
      ...input.retainedClosedExecutionIds,
    ]),
  ].sort();
}

export function requireWorkflowTypesCovered(
  corpus: readonly ReplayCorpusItem[],
): { ok: true } | { ok: false; reason: string } {
  const types = new Set(
    corpus.map((c) => c.workflowType).filter((t) => t !== "unknown"),
  );
  if (!types.has("RunTaskWorkflow")) {
    return { ok: false, reason: "corpus missing RunTaskWorkflow history" };
  }
  if (!types.has("CommitTaskWorkflow")) {
    return { ok: false, reason: "corpus missing CommitTaskWorkflow history" };
  }
  return { ok: true };
}

/** Gate failure must leave current unchanged — pure predicate helpers. */
export function maySwitchCurrent(input: {
  attestation: DeployGateAttestationV1;
  candidateSha: string;
  workflowBundleDigest: string;
  operationId: string;
  corpusDigest: string;
  historiesReplayed: number;
}): boolean {
  const v = validateDeployGateAttestation(input.attestation, {
    candidateSha: input.candidateSha,
    workflowBundleDigest: input.workflowBundleDigest,
    operationId: input.operationId,
    corpusDigest: input.corpusDigest,
    historiesReplayed: input.historiesReplayed,
  });
  return v.ok;
}

/**
 * Build the exact corpus that will be replayed from a single directory of
 * `*.history.json` files. Kind is inferred from filename prefix `live-`.
 */
export function loadCorpusFromReplayDir(
  corpusDir: string,
  inferWorkflowType: (history: unknown) => ReplayCorpusItem["workflowType"],
): ReplayCorpusItem[] {
  if (!fs.existsSync(corpusDir)) {
    throw new Error(`corpus dir missing: ${corpusDir}`);
  }
  const corpus: ReplayCorpusItem[] = [];
  for (const name of fs.readdirSync(corpusDir).sort()) {
    if (!name.endsWith(".history.json")) continue;
    const abs = path.join(corpusDir, name);
    const st = fs.lstatSync(abs);
    if (st.isSymbolicLink()) {
      throw new Error(`symlink rejected in corpus: ${name}`);
    }
    if (!st.isFile()) continue;
    const raw = fs.readFileSync(abs, "utf8");
    const kind: ReplayCorpusKind = name.startsWith("live-") ? "live" : "golden";
    const parsed = JSON.parse(raw) as unknown;
    corpus.push({
      identity: `${kind}:${name}`,
      sha256: digestBytes(raw),
      kind,
      workflowType: inferWorkflowType(parsed),
    });
  }
  return corpus;
}

export function digestWorkflowBundle(candidateRoot: string): string {
  const wfRoot = path.join(candidateRoot, "dist/workflows");
  const files: { relativePath: string; abs: string }[] = [];
  const walk = (dir: string, base: string) => {
    if (!fs.existsSync(dir)) return;
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, ent.name);
      if (ent.isSymbolicLink()) continue;
      if (ent.isDirectory()) walk(abs, base);
      else if (ent.isFile()) {
        files.push({
          relativePath: path.relative(base, abs).split(path.sep).join("/"),
          abs,
        });
      }
    }
  };
  walk(wfRoot, wfRoot);
  const bundleHash = createHash("sha256");
  for (const f of files.sort((a, b) =>
    a.relativePath < b.relativePath ? -1 : 1,
  )) {
    bundleHash.update(f.relativePath);
    bundleHash.update(fs.readFileSync(f.abs));
  }
  return bundleHash.digest("hex");
}

/** Bounded latest-attempt record written for every gate PASS/FAIL. */
export interface DeployGateLastAttemptV1 {
  readonly operationId: string;
  readonly candidateReleaseSha: string;
  readonly result: "pass" | "fail";
  readonly createdAtUtc: string;
  readonly corpusDigest: string;
  readonly historiesReplayed: number;
  readonly failureCode?: string;
  readonly failureReason?: string;
}

/**
 * Independently recompute expected corpus digest/count from the actual replay
 * input directory — never read these from the attestation itself.
 */
export function computeExpectedCorpusAuthority(
  corpusDir: string,
  inferWorkflowType: (history: unknown) => ReplayCorpusItem["workflowType"],
): { corpusDigest: string; historiesReplayed: number; corpus: ReplayCorpusItem[] } {
  const corpus = loadCorpusFromReplayDir(corpusDir, inferWorkflowType);
  return {
    corpus,
    corpusDigest: corpusDigestOf(corpus),
    historiesReplayed: corpus.length,
  };
}

/**
 * Delete temporary live/combined Event History files after gate attestation.
 * Retains bounded metadata/attestation only.
 */
export function deleteTemporaryGateHistories(corpusDir: string): string[] {
  if (!fs.existsSync(corpusDir)) return [];
  const removed: string[] = [];
  for (const name of fs.readdirSync(corpusDir)) {
    if (!name.endsWith(".history.json")) continue;
    const abs = path.join(corpusDir, name);
    const st = fs.lstatSync(abs);
    if (st.isSymbolicLink()) {
      throw new Error(`symlink rejected during corpus cleanup: ${name}`);
    }
    fs.unlinkSync(abs);
    removed.push(name);
  }
  return removed.sort();
}

export function writeDeployGateLastAttempt(
  gateRoot: string,
  attempt: DeployGateLastAttemptV1,
): string {
  fs.mkdirSync(gateRoot, { recursive: true, mode: 0o755 });
  const out = path.join(gateRoot, "last-attempt.json");
  const tmp = `${out}.tmp`;
  fs.writeFileSync(tmp, `${JSON.stringify(attempt)}\n`, { mode: 0o600 });
  fs.renameSync(tmp, out);
  return out;
}
