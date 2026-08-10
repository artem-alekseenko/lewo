/**
 * Host lifecycle CLI used by Ansible-installed bash scripts (TA013.3).
 * Invoked as: node dist/lifecycle/cli.js <command> ...
 */

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { verifyAuthorizationDigest } from "../canonical/review-snapshot-authorization.js";
import { decodeReviewSnapshotRef } from "../decode/review.js";
import { assertEventHistorySafe } from "../replay/event-history-safety.js";
import { STORAGE_CAPABILITY_IDS } from "../runtime/capability-ids.js";
import {
  annotateCapabilityMembers,
  buildBackupManifest,
  canonicalizeManifest,
  verifyManifestAgainstTree,
  verifyManifestMembers,
} from "./backup-manifest.js";
import {
  acquireMaintenanceLock,
  acquireMaintenanceTransaction,
  generateTransactionToken,
  mayUseLockFallback,
  releaseMaintenanceLock,
  releaseMaintenanceTransaction,
  renewMaintenanceTransaction,
  type MaintenanceOperation,
} from "./maintenance-lock.js";
import {
  applyCommitAuthorityToMappings,
  deriveCommitAuthorityFromHistories,
} from "./commit-authority.js";
import {
  parseDataRestoreEvidence,
  runtimeAuthorityFromImagesEnv,
  sha256HexOfFileBytes,
  validateAuthorityReapplicationEvidence,
  validateRestoreCompatibility,
} from "./restore-compatibility.js";
import { rpoBreached } from "./recovery-model.js";
import {
  buildDeployGateAttestation,
  computeExpectedCorpusAuthority,
  deleteTemporaryGateHistories,
  digestWorkflowBundle,
  loadCorpusFromReplayDir,
  validateDeployGateAttestation,
  requireWorkflowTypesCovered,
  writeDeployGateLastAttempt,
  type DeployGateLastAttemptV1,
  type ReplayCorpusItem,
} from "./replay-gate.js";
import {
  buildReleaseManifest,
  decideReleaseReuse,
  loadReleaseManifest,
  orderReleasesByChronology,
  proveCandidateMatchesSource,
  verifyExistingReleaseContents,
  writeReleaseManifest,
} from "./release-identity.js";
import {
  PROTECTED_SCOPES_SCHEMA_VERSION,
  decideScopeRetention,
  deleteRunScopeUnderCapability,
  deleteSnapshotObjectContained,
  documentedRetentionCapabilityClasses,
  enumerateCanonicalSnapshotAuthorizations,
  enumerateCanonicalSnapshotObjects,
  formatDeletionReport,
  listReleaseCandidatesForPrune,
  mayResticForgetPrune,
  planSnapshotObjectGc,
  deriveReleasePath,
  type ProtectedScopesDocumentV1,
} from "./retention.js";
import {
  buildProtectedScopesFromMappings,
  mapExecutionToScopeKey,
} from "./scope-mapping.js";
import {
  assertLocalScopesCoveredByAuthority,
  emptyScopeRetentionLedger,
  loadScopeRetentionLedgerOrEmpty,
  mergeProtectedScopesWithLedger,
  observationsFromProtectedBuild,
  pruneTerminalScopeRetentionRecords,
  saveScopeRetentionLedger,
  updateLedgerFromAuthoritativeObservations,
  verifyScopeRetentionLedger,
} from "./scope-retention-authority.js";
import {
  acquireLiveCorpus,
  createComposeTemporalAdminCli,
  createFakeTemporalAdminCli,
  historyFileName,
  removeLiveCorpusDir,
  taskQueueHasMatchingPoller,
  type TemporalAdminCli,
  type TemporalExecutionRef,
} from "./temporal-corpus.js";
import {
  assertRunningImageIsTarget,
  formatRuntimeImagesEnv,
  parseRuntimeImagesEnv,
  planTemporalUpgradePath,
  refusePostgresMajorUpgrade,
} from "./temporal-upgrade.js";
import {
  backupScheduleSatisfiesRpo,
  quiesceUnits,
  restorePriorActiveServices,
  type ServiceController,
} from "./quiesce.js";

function argValue(args: string[], name: string): string | undefined {
  const i = args.indexOf(name);
  if (i < 0) return undefined;
  return args[i + 1];
}

function requireArg(args: string[], name: string): string {
  const v = argValue(args, name);
  if (!v) throw new Error(`missing ${name}`);
  return v;
}

function walkFiles(dir: string, base = dir): { relativePath: string; abs: string }[] {
  const out: { relativePath: string; abs: string }[] = [];
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const abs = path.join(dir, ent.name);
    if (ent.isSymbolicLink()) continue;
    if (ent.isDirectory()) out.push(...walkFiles(abs, base));
    else if (ent.isFile()) {
      out.push({
        relativePath: path.relative(base, abs).split(path.sep).join("/"),
        abs,
      });
    }
  }
  return out;
}

function cmdLockAcquire(args: string[]): void {
  const result = acquireMaintenanceLock({
    lockPath: requireArg(args, "--lock"),
    operation: requireArg(args, "--operation") as MaintenanceOperation,
    holder: requireArg(args, "--holder"),
  });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(2);
  }
  process.stdout.write(`${JSON.stringify(result.record)}\n`);
}

function cmdLockRelease(args: string[]): void {
  releaseMaintenanceLock({
    lockPath: requireArg(args, "--lock"),
    expectedPid: Number(requireArg(args, "--pid")),
  });
}

function cmdLockFallbackAllowed(args: string[]): void {
  const r = mayUseLockFallback({
    runtimeMode: argValue(args, "--runtime-mode") ?? process.env.LEWO_RUNTIME_MODE,
    allowFallbackEnv:
      argValue(args, "--allow-fallback") ??
      process.env.LEWO_LIFECYCLE_ALLOW_LOCK_FALLBACK,
  });
  if (!r.ok) {
    console.error(r.reason);
    process.exit(2);
  }
  process.stdout.write("fallback_allowed=true\n");
}

function cmdTransactionAcquire(args: string[]): void {
  const token = argValue(args, "--token") ?? generateTransactionToken();
  const result = acquireMaintenanceTransaction({
    lockPath: requireArg(args, "--lock"),
    operationId: requireArg(args, "--operation-id"),
    token,
    ...(argValue(args, "--ttl-seconds")
      ? { ttlSeconds: Number(requireArg(args, "--ttl-seconds")) }
      : {}),
  });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(2);
  }
  // Token is returned once for the operator/playbook to renew/release.
  process.stdout.write(
    `${JSON.stringify({ lease: result.lease, token })}\n`,
  );
}

function cmdTransactionRenew(args: string[]): void {
  const result = renewMaintenanceTransaction({
    lockPath: requireArg(args, "--lock"),
    operationId: requireArg(args, "--operation-id"),
    token: requireArg(args, "--token"),
    ...(argValue(args, "--ttl-seconds")
      ? { ttlSeconds: Number(requireArg(args, "--ttl-seconds")) }
      : {}),
  });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(2);
  }
  process.stdout.write(`${JSON.stringify(result.lease)}\n`);
}

function cmdTransactionRelease(args: string[]): void {
  const result = releaseMaintenanceTransaction({
    lockPath: requireArg(args, "--lock"),
    operationId: requireArg(args, "--operation-id"),
    token: requireArg(args, "--token"),
  });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(2);
  }
  process.stdout.write("transaction_released=true\n");
}

function cmdValidateRestoreCompatibility(args: string[]): void {
  const manifest = JSON.parse(
    fs.readFileSync(requireArg(args, "--manifest"), "utf8"),
  ) as {
    temporalServerVersion: string;
    temporalServerImageRef: string;
    postgresImage: string;
  };
  const envRaw = fs.readFileSync(requireArg(args, "--runtime-images-env"), "utf8");
  const selectedOrErr = runtimeAuthorityFromImagesEnv({
    runtimeImagesEnvRaw: envRaw,
    postgresImage: requireArg(args, "--postgres-image"),
    temporalServerVersion: requireArg(args, "--temporal-version"),
  });
  if ("ok" in selectedOrErr && selectedOrErr.ok === false) {
    console.error(selectedOrErr.reason);
    process.exit(2);
  }
  const selected = selectedOrErr as Exclude<
    typeof selectedOrErr,
    { ok: false; reason: string }
  >;
  const result = validateRestoreCompatibility({ manifest, selected });
  process.stdout.write(`${JSON.stringify(result)}\n`);
  if (!result.compatible) process.exit(2);
}

function cmdValidateAuthorityEvidence(args: string[]): void {
  const phase1 = parseDataRestoreEvidence(
    JSON.parse(fs.readFileSync(requireArg(args, "--phase1"), "utf8")),
  );
  if ("ok" in phase1 && phase1.ok === false) {
    console.error(phase1.reason);
    process.exit(2);
  }
  const authority = JSON.parse(
    fs.readFileSync(requireArg(args, "--authority"), "utf8"),
  );
  const v = validateAuthorityReapplicationEvidence({
    evidence: authority,
    phase1: phase1 as Exclude<typeof phase1, { ok: false; reason: string }>,
  });
  if (!v.ok) {
    console.error(v.reason);
    process.exit(2);
  }
  process.stdout.write("authority_evidence=ok\n");
}

function cmdSha256File(args: string[]): void {
  const bytes = fs.readFileSync(requireArg(args, "--file"));
  process.stdout.write(`${sha256HexOfFileBytes(bytes)}\n`);
}

function cmdBackupManifest(args: string[]): void {
  const stage = requireArg(args, "--stage");
  const out = requireArg(args, "--out");
  const meta = JSON.parse(
    fs.readFileSync(path.join(stage, "deployment/meta.json"), "utf8"),
  ) as Record<string, string>;
  const members = annotateCapabilityMembers(
    walkFiles(stage)
      .filter((f) => f.relativePath !== "MANIFEST.json")
      .map((f) => {
        const buf = fs.readFileSync(f.abs);
        return {
          relativePath: f.relativePath,
          sha256: createHash("sha256").update(buf).digest("hex"),
          bytes: buf.length,
        };
      }),
  );
  const requireMeta = (key: string): string => {
    const v = meta[key];
    if (!v) throw new Error(`deployment/meta.json missing ${key}`);
    return v;
  };
  const manifest = buildBackupManifest({
    createdAtUtc: meta.createdAtUtc ?? new Date().toISOString(),
    backupId: requireMeta("backupId"),
    applicationReleaseSha: requireMeta("applicationReleaseSha"),
    temporalServerVersion: requireMeta("temporalServerVersion"),
    temporalServerImageRef: requireMeta("temporalServerImageRef"),
    postgresImage: requireMeta("postgresImage"),
    temporalNamespace: requireMeta("temporalNamespace"),
    repositoryKey: requireMeta("repositoryKey"),
    commitTargetRef: requireMeta("commitTargetRef"),
    pinsChecksum: requireMeta("pinsChecksum"),
    members,
  });
  fs.writeFileSync(out, canonicalizeManifest(manifest));
}

function cmdVerifyManifest(args: string[]): void {
  const manifestPath = requireArg(args, "--manifest");
  const stageRoot = argValue(args, "--stage-root");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  if (stageRoot) {
    const v = verifyManifestAgainstTree({ manifest, stageRoot });
    if (!v.ok) {
      console.error(v.reason);
      process.exit(2);
    }
  } else {
    const v = verifyManifestMembers(manifest);
    if (!v.ok) {
      console.error(v.reason);
      process.exit(2);
    }
  }
  process.stdout.write("verify-manifest=ok\n");
}

function cmdVerifyRestoreStaging(args: string[]): void {
  const root = requireArg(args, "--restore-root");
  const found = walkFiles(root).find((f) =>
    f.relativePath.endsWith("MANIFEST.json"),
  );
  if (!found) {
    console.error("MANIFEST.json missing");
    process.exit(2);
  }
  const stageRoot = path.dirname(found.abs);
  const manifest = JSON.parse(fs.readFileSync(found.abs, "utf8"));
  const v = verifyManifestAgainstTree({ manifest, stageRoot });
  if (!v.ok) {
    console.error(v.reason);
    process.exit(2);
  }
  process.stdout.write("verify-restore-staging=ok\n");
}

function cmdResticLatestSnapshot(): void {
  let data = "";
  process.stdin.setEncoding("utf8");
  process.stdin.on("data", (c) => {
    data += c;
  });
  process.stdin.on("end", () => {
    const snaps = JSON.parse(data) as { id: string; time: string }[];
    if (!Array.isArray(snaps) || snaps.length === 0) {
      process.exit(2);
    }
    snaps.sort((a, b) => (a.time < b.time ? -1 : a.time > b.time ? 1 : 0));
    process.stdout.write(`${snaps[snaps.length - 1]!.id}\n`);
  });
}

function inferWorkflowType(
  history: unknown,
): ReplayCorpusItem["workflowType"] {
  const text = JSON.stringify(history);
  if (text.includes("CommitTaskWorkflow")) return "CommitTaskWorkflow";
  if (text.includes("RunTaskWorkflow")) return "RunTaskWorkflow";
  return "unknown";
}

function resolveAdminCli(args: string[]): TemporalAdminCli {
  const fakePath = argValue(args, "--fake-admin") ?? process.env.LEWO_TEMPORAL_FAKE_ADMIN;
  if (fakePath) {
    const fake = JSON.parse(fs.readFileSync(fakePath, "utf8")) as {
      open?: TemporalExecutionRef[];
      closed?: TemporalExecutionRef[];
      histories?: Record<string, string>;
      failList?: boolean | string;
      failFetchIds?: string[];
    };
    return createFakeTemporalAdminCli(fake);
  }
  return createComposeTemporalAdminCli({
    composeFile: requireArg(args, "--compose-file"),
    composeProject:
      argValue(args, "--compose-project") ??
      process.env.LEWO_TEMPORAL_COMPOSE_PROJECT ??
      "lewo-agent-orchestration-prod",
  });
}

function cmdAcquireLiveCorpus(args: string[]): void {
  const dest = requireArg(args, "--dest");
  const namespace =
    argValue(args, "--namespace") ??
    process.env.LEWO_TEMPORAL_NAMESPACE ??
    "";
  if (!namespace) throw new Error("namespace required");
  fs.mkdirSync(dest, { recursive: true, mode: 0o700 });
  const admin = resolveAdminCli(args);
  const result = acquireLiveCorpus({ admin, namespace, destDir: dest });
  if (!result.ok) {
    console.error(result.reason);
    removeLiveCorpusDir(dest);
    process.exit(2);
  }
  process.stdout.write(
    `${JSON.stringify({
      bootstrapEmpty: result.bootstrapEmpty,
      count: result.writtenFiles.length,
      files: result.writtenFiles,
      enumeration: result.enumeration,
      executions: result.executions.map((e) => ({
        workflowId: e.workflowId,
        runId: e.runId,
        status: e.status,
        workflowType: e.workflowType,
        closedAtUtc: e.closedAtUtc,
        historyFile: historyFileName(e),
      })),
    })}\n`,
  );
}

function writeGateAttemptRecords(input: {
  attemptDir: string;
  gateRoot?: string;
  attempt: DeployGateLastAttemptV1;
}): void {
  fs.mkdirSync(input.attemptDir, { recursive: true, mode: 0o755 });
  const tmp = path.join(input.attemptDir, "last-attempt.json.tmp");
  const out = path.join(input.attemptDir, "last-attempt.json");
  fs.writeFileSync(tmp, `${JSON.stringify(input.attempt)}\n`);
  fs.renameSync(tmp, out);

  // Canonical bounded latest-attempt under deploy-gate/ (metrics authority).
  const gateRoot =
    input.gateRoot ??
    process.env.LEWO_DEPLOY_GATE_ROOT ??
    path.dirname(path.dirname(input.attemptDir));
  writeDeployGateLastAttempt(gateRoot, input.attempt);
}

function cmdReplayGate(args: string[]): void {
  const candidateSha = requireArg(args, "--candidate-sha");
  const candidateRoot = requireArg(args, "--candidate-root");
  const corpusDir = requireArg(args, "--corpus-dir");
  const attestationOut = requireArg(args, "--attestation-out");
  const attemptDir =
    argValue(args, "--attempt-dir") ?? path.dirname(attestationOut);
  const operationId = requireArg(args, "--operation-id");
  const gateRoot = argValue(args, "--gate-root");

  const finalizeFail = (reason: string, code: string, corpus: ReplayCorpusItem[]) => {
    const att = buildDeployGateAttestation({
      candidateReleaseSha: candidateSha,
      candidateWorkflowBundleDigest: "0".repeat(64),
      temporalSdkVersion: "unknown",
      corpus,
      result: "fail",
      failureReason: reason,
      operationId,
    });
    fs.writeFileSync(attestationOut, `${JSON.stringify(att)}\n`);
    writeGateAttemptRecords({
      attemptDir,
      ...(gateRoot ? { gateRoot } : {}),
      attempt: {
        operationId,
        candidateReleaseSha: candidateSha,
        result: "fail",
        createdAtUtc: new Date().toISOString(),
        corpusDigest: att.corpusDigest,
        historiesReplayed: att.historiesReplayed,
        failureCode: code,
        failureReason: reason,
      },
    });
    // Operation-temporary histories must not remain after FAIL.
    try {
      deleteTemporaryGateHistories(corpusDir);
    } catch {
      /* best-effort cleanup */
    }
    process.exit(2);
  };

  // Safety-validate every history that will be replayed.
  for (const name of fs.readdirSync(corpusDir).sort()) {
    if (!name.endsWith(".history.json")) continue;
    const abs = path.join(corpusDir, name);
    const raw = fs.readFileSync(abs, "utf8");
    try {
      assertEventHistorySafe(raw);
    } catch (e) {
      finalizeFail(
        `unsafe history ${name}: ${e instanceof Error ? e.message : String(e)}`,
        "unsafe_history",
        [],
      );
    }
  }

  const corpus = loadCorpusFromReplayDir(corpusDir, inferWorkflowType);
  const covered = requireWorkflowTypesCovered(corpus);
  if (!covered.ok) {
    finalizeFail(covered.reason, "corpus_coverage", corpus);
  }

  const bundleDigest = digestWorkflowBundle(candidateRoot);
  let sdkVersion = "unknown";
  try {
    const pkg = JSON.parse(
      fs.readFileSync(path.join(candidateRoot, "package.json"), "utf8"),
    ) as { dependencies?: Record<string, string> };
    sdkVersion = pkg.dependencies?.["@temporalio/worker"] ?? "unknown";
  } catch {
    /* keep unknown */
  }

  // Independently compute expected corpus authority BEFORE deleting histories.
  const expected = computeExpectedCorpusAuthority(corpusDir, inferWorkflowType);

  // Replay BOTH golden and live from the same corpusDir (attestation == replay).
  const npmBin = process.env.LEWO_NPM_BIN ?? "npm";
  const npmReplay = spawnSync(npmBin, ["run", "test:replay"], {
    cwd: candidateRoot,
    encoding: "utf8",
    env: { ...process.env, LEWO_REPLAY_CORPUS_DIR: corpusDir },
  });
  if (npmReplay.status !== 0) {
    const att = buildDeployGateAttestation({
      candidateReleaseSha: candidateSha,
      candidateWorkflowBundleDigest: bundleDigest,
      temporalSdkVersion: sdkVersion,
      corpus,
      result: "fail",
      failureReason: `candidate replay failed:\n${npmReplay.stdout}\n${npmReplay.stderr}`,
      operationId,
    });
    fs.writeFileSync(attestationOut, `${JSON.stringify(att)}\n`);
    writeGateAttemptRecords({
      attemptDir,
      ...(gateRoot ? { gateRoot } : {}),
      attempt: {
        operationId,
        candidateReleaseSha: candidateSha,
        result: "fail",
        createdAtUtc: new Date().toISOString(),
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed,
        failureCode: "replay_failed",
        failureReason: "replay_failed",
      },
    });
    // Persist independent expected values for deploy validate before cleanup.
    fs.writeFileSync(
      path.join(attemptDir, "expected-corpus.json"),
      `${JSON.stringify({
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed,
      })}\n`,
    );
    deleteTemporaryGateHistories(corpusDir);
    process.exit(2);
  }

  const att = buildDeployGateAttestation({
    candidateReleaseSha: candidateSha,
    candidateWorkflowBundleDigest: bundleDigest,
    temporalSdkVersion: sdkVersion,
    corpus,
    result: "pass",
    operationId,
  });
  // Bind: attestation must match independently derived expected corpus values.
  const v = validateDeployGateAttestation(att, {
    candidateSha,
    workflowBundleDigest: bundleDigest,
    corpusDigest: expected.corpusDigest,
    historiesReplayed: expected.historiesReplayed,
    replayedCorpus: expected.corpus,
  });
  if (!v.ok) {
    console.error(v.reason);
    writeGateAttemptRecords({
      attemptDir,
      ...(gateRoot ? { gateRoot } : {}),
      attempt: {
        operationId,
        candidateReleaseSha: candidateSha,
        result: "fail",
        createdAtUtc: new Date().toISOString(),
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed,
        failureCode: "attestation_mismatch",
        failureReason: v.reason,
      },
    });
    deleteTemporaryGateHistories(corpusDir);
    process.exit(2);
  }
  fs.writeFileSync(attestationOut, `${JSON.stringify(att)}\n`);
  fs.writeFileSync(
    path.join(attemptDir, "expected-corpus.json"),
    `${JSON.stringify({
      corpusDigest: expected.corpusDigest,
      historiesReplayed: expected.historiesReplayed,
    })}\n`,
  );
  writeGateAttemptRecords({
    attemptDir,
    ...(gateRoot ? { gateRoot } : {}),
    attempt: {
      operationId,
      candidateReleaseSha: candidateSha,
      result: "pass",
      createdAtUtc: att.createdAtUtc,
      corpusDigest: expected.corpusDigest,
      historiesReplayed: expected.historiesReplayed,
    },
  });
  // Retain only bounded metadata/attestation — delete temporary histories.
  deleteTemporaryGateHistories(corpusDir);
}

function cmdValidateAttestation(args: string[]): void {
  const raw = JSON.parse(fs.readFileSync(requireArg(args, "--attestation"), "utf8"));
  const expectedSha = argValue(args, "--candidate-sha");
  const expectedDigest = argValue(args, "--bundle-digest");
  const expectedCorpusDigest = argValue(args, "--corpus-digest");
  const expectedHistoriesRaw = argValue(args, "--histories-replayed");
  const expectedOperationId = argValue(args, "--operation-id");
  const v = validateDeployGateAttestation(raw, {
    ...(expectedSha ? { candidateSha: expectedSha } : {}),
    ...(expectedDigest ? { workflowBundleDigest: expectedDigest } : {}),
    ...(expectedCorpusDigest ? { corpusDigest: expectedCorpusDigest } : {}),
    ...(expectedHistoriesRaw
      ? { historiesReplayed: Number(expectedHistoriesRaw) }
      : {}),
    ...(expectedOperationId ? { operationId: expectedOperationId } : {}),
  });
  if (!v.ok) {
    console.error(v.reason);
    process.exit(2);
  }
  process.stdout.write("attestation=pass\n");
}

function cmdRetentionExecute(args: string[]): void {
  const capBase = requireArg(args, "--cap-base");
  const protectedPath = requireArg(args, "--protected");
  const out = requireArg(args, "--out");
  const dryRun = args.includes("--dry-run");
  const releasesRoot = argValue(args, "--releases-root");
  const currentSha = argValue(args, "--current-sha");
  const previousSha = argValue(args, "--previous-sha") ?? null;
  const inProgressSha = argValue(args, "--in-progress-sha") ?? null;
  const ledgerPathForPrune = argValue(args, "--ledger");

  if (!fs.existsSync(protectedPath)) {
    const report = formatDeletionReport([], true, {
      authoritative: false,
      failClosed: true,
      reason: "missing protected scopes authority",
      capabilityClasses: documentedRetentionCapabilityClasses(),
    });
    fs.writeFileSync(out, report);
    process.exit(3); // distinct from success
  }

  const protectedJson = JSON.parse(
    fs.readFileSync(protectedPath, "utf8"),
  ) as Partial<ProtectedScopesDocumentV1>;

  if (protectedJson.schemaVersion !== PROTECTED_SCOPES_SCHEMA_VERSION) {
    console.error("unsupported protected-scopes schema");
    process.exit(2);
  }
  if (protectedJson.temporalLookupAmbiguous) {
    const report = formatDeletionReport([], dryRun, {
      authoritative: false,
      failClosed: true,
      reason: "ambiguous Temporal protected-scope enumeration",
    });
    fs.writeFileSync(out, report);
    process.exit(3);
  }

  const nowUtc = protectedJson.nowUtc ?? new Date().toISOString();
  const open = new Set(protectedJson.openScopes ?? []);
  const deletions: { path: string; reason: string }[] = [];
  let candidates = 0;
  let retentionOpsFailed = false;
  const terminalDeletedScopeKeys = new Set<string>();
  const scopesNeedingAuthorizationAuthority = new Set<string>();

  const retainedScopeKeys = new Set<string>(
    protectedJson.retainedScopeKeysForGc ?? [
      ...open,
      ...(protectedJson.closedScopes ?? []).map((c) => c.scopeKey),
    ],
  );

  // Local scopes without Temporal mapping or durable ledger ⇒ fail closed.
  const ledgerPath = ledgerPathForPrune;
  if (ledgerPath) {
    const loaded = loadScopeRetentionLedgerOrEmpty({
      ledgerPath,
      namespace: protectedJson.namespace ?? "unknown",
      nowUtc,
    });
    if (!loaded.ok) {
      const report = formatDeletionReport([], dryRun, {
        authoritative: false,
        failClosed: true,
        reason: loaded.reason,
      });
      fs.writeFileSync(out, report);
      process.exit(3);
    }
    const localScopes = new Set<string>();
    for (const cap of STORAGE_CAPABILITY_IDS) {
      if (cap === "snapshot-objects") continue;
      const runsDir = path.join(capBase, cap, "runs");
      if (!fs.existsSync(runsDir)) continue;
      for (const name of fs.readdirSync(runsDir)) {
        const abs = path.join(runsDir, name);
        try {
          if (fs.lstatSync(abs).isDirectory()) localScopes.add(name);
        } catch {
          /* ignore */
        }
      }
    }
    const covered = assertLocalScopesCoveredByAuthority({
      localScopeKeys: [...localScopes],
      openScopes: open,
      closedScopeKeys: new Set(
        (protectedJson.closedScopes ?? []).map((c) => c.scopeKey),
      ),
      ledger: loaded.ledger,
    });
    if (!covered.ok) {
      const report = formatDeletionReport([], dryRun, {
        authoritative: true,
        failClosed: true,
        reason: covered.reason,
      });
      fs.writeFileSync(out, report);
      process.exit(3);
    }
  }

  for (const closed of protectedJson.closedScopes ?? []) {
    const d = decideScopeRetention({
      scopeKey: closed.scopeKey,
      closedAtUtc: closed.closedAtUtc,
      isOpen: open.has(closed.scopeKey) ? true : false,
      nowUtc,
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: Boolean(closed.commitAuthorityRequired),
    });
    if (d.action === "fail_closed") {
      const report = formatDeletionReport([], dryRun, {
        authoritative: true,
        failClosed: true,
        reason: d.reason,
      });
      fs.writeFileSync(out, report);
      process.exit(3);
    }
    if (d.action === "delete_candidate") {
      retainedScopeKeys.delete(closed.scopeKey);
    } else {
      retainedScopeKeys.add(closed.scopeKey);
    }
  }

  for (const closed of protectedJson.closedScopes ?? []) {
    const d = decideScopeRetention({
      scopeKey: closed.scopeKey,
      closedAtUtc: closed.closedAtUtc,
      isOpen: open.has(closed.scopeKey) ? true : false,
      nowUtc,
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: Boolean(closed.commitAuthorityRequired),
    });
    if (d.action !== "delete_candidate") continue;
    candidates += 1;
    let allSelectedAbsent = true;
    let selectedAny = false;
    for (const cap of STORAGE_CAPABILITY_IDS) {
      if (cap === "snapshot-objects") continue; // handled by mark-and-sweep
      const capRoot = path.join(capBase, cap);
      if (!fs.existsSync(capRoot)) continue;
      const scopePath = path.join(capRoot, "runs", closed.scopeKey);
      const existedBefore = fs.existsSync(scopePath);
      // Already-absent dirs do not alone prove eligibility; this scope is still
      // a delete_candidate in this execution, so post-op absence may count.
      selectedAny = true;
      try {
        const r = deleteRunScopeUnderCapability({
          capabilityRoot: capRoot,
          scopeKey: closed.scopeKey,
          dryRun,
        });
        if (r.deleted || dryRun || existedBefore) {
          deletions.push({
            path: `cap:${cap}/runs/${closed.scopeKey}`,
            reason: d.reason,
          });
        }
        if (!dryRun && fs.existsSync(scopePath)) {
          allSelectedAbsent = false;
          retentionOpsFailed = true;
        }
      } catch (e) {
        console.error(e);
        retentionOpsFailed = true;
        allSelectedAbsent = false;
        process.exit(2);
      }
    }
    if (!dryRun && selectedAny && allSelectedAbsent) {
      terminalDeletedScopeKeys.add(closed.scopeKey);
    }
  }

  // SnapshotObject GC — canonical enumeration; never trust protected JSON lists.
  const snapshotRoot = path.join(capBase, "snapshot-objects");
  if (fs.existsSync(snapshotRoot)) {
    const objects = enumerateCanonicalSnapshotObjects({ snapshotObjectsRoot: snapshotRoot });
    const authRoot = path.join(capBase, "snapshot-authorizations");
    const authEnum = enumerateCanonicalSnapshotAuthorizations({
      snapshotAuthorizationsRoot: authRoot,
      retainedScopeKeys,
      decodeAndVerify(raw, scopeKey) {
        try {
          const ref = decodeReviewSnapshotRef(raw);
          verifyAuthorizationDigest(ref);
          if (ref.authorization.createdForExecutionScopeKey !== scopeKey) {
            return {
              ok: false,
              reason: `createdForExecutionScopeKey mismatch: expected ${scopeKey}`,
            };
          }
          return {
            ok: true,
            referencedObjectIds: [ref.authorization.objectRef.objectId],
          };
        } catch (e) {
          return {
            ok: false,
            reason: e instanceof Error ? e.message : String(e),
          };
        }
      },
    });
    if (!authEnum.ok) {
      console.error(authEnum.reason);
      retentionOpsFailed = true;
      process.exit(2);
    }
    for (const a of authEnum.authorizations) {
      const scopeKey = a.path.split(/[/\\]/)[0];
      if (scopeKey && retainedScopeKeys.has(scopeKey)) {
        scopesNeedingAuthorizationAuthority.add(scopeKey);
      }
    }
    const plan = planSnapshotObjectGc({
      objects,
      authorizations: authEnum.authorizations,
      nowUtc,
      graceDays: 37,
    });
    if (plan.some((p) => p.action === "abort")) {
      const abort = plan.find((p) => p.action === "abort");
      console.error(abort && "reason" in abort ? abort.reason : "gc abort");
      retentionOpsFailed = true;
      process.exit(2);
    }
    for (const p of plan) {
      if (p.action !== "delete") continue;
      candidates += 1;
      try {
        const r = deleteSnapshotObjectContained({
          snapshotObjectsRoot: snapshotRoot,
          objectId: p.objectId,
          dryRun,
        });
        deletions.push({
          path: `snapshot-object:${p.objectId}`,
          reason: p.reason,
        });
        void r;
      } catch (e) {
        console.error(e);
        retentionOpsFailed = true;
        process.exit(2);
      }
    }
  }

  // Release GC planner → execute (chronology from manifests, never SHA lexical sort)
  if (releasesRoot && currentSha && fs.existsSync(releasesRoot)) {
    const shas = fs
      .readdirSync(releasesRoot)
      .filter((n) => /^[0-9a-f]{7,64}$/.test(n));
    const chronology: {
      sha: string;
      installedAtUtc: string;
      successfullyDeployedAtUtc?: string;
      operationSequence?: number;
    }[] = [];
    for (const sha of shas) {
      const releasePath = deriveReleasePath({ releasesRoot, releaseSha: sha });
      const loaded = loadReleaseManifest(releasePath);
      if (!loaded.ok) {
        const report = formatDeletionReport(deletions, dryRun, {
          authoritative: true,
          failClosed: true,
          reason: `release manifest missing for ${sha}: ${loaded.reason}`,
          capabilityClasses: documentedRetentionCapabilityClasses(),
        });
        fs.writeFileSync(out, report);
        process.exit(2);
      }
      chronology.push({
        sha,
        installedAtUtc: loaded.manifest.installedAtUtc,
        ...(loaded.manifest.successfullyDeployedAtUtc
          ? { successfullyDeployedAtUtc: loaded.manifest.successfullyDeployedAtUtc }
          : {}),
        ...(loaded.manifest.operationSequence !== undefined
          ? { operationSequence: loaded.manifest.operationSequence }
          : {}),
      });
    }
    const orderedShas = orderReleasesByChronology(chronology);
    const plan = listReleaseCandidatesForPrune({
      releaseShas: orderedShas,
      currentSha,
      previousRollbackSha: previousSha,
      inProgressDeploySha: inProgressSha,
      chronology,
    });
    for (const sha of plan.prune) {
      candidates += 1;
      const releasePath = deriveReleasePath({ releasesRoot, releaseSha: sha });
      deletions.push({ path: `release:${sha}`, reason: "release prune" });
      if (!dryRun && fs.existsSync(releasePath)) {
        fs.rmSync(releasePath, { recursive: true, force: false });
      }
    }
  }

  // Terminal ledger pruning — only after successful retention ops; dry-run preserves.
  if (ledgerPath && fs.existsSync(ledgerPath)) {
    const loaded = loadScopeRetentionLedgerOrEmpty({
      ledgerPath,
      namespace: protectedJson.namespace ?? "unknown",
      nowUtc,
    });
    if (!loaded.ok) {
      console.error(loaded.reason);
      process.exit(2);
    }
    const pruned = pruneTerminalScopeRetentionRecords({
      previous: loaded.ledger,
      nowUtc,
      temporalOpenScopeKeys: open,
      terminalDeletedScopeKeys,
      scopesNeedingAuthorizationAuthority,
      dryRun,
      retentionOpsFailed,
    });
    if (!pruned.ok) {
      console.error(pruned.reason);
      process.exit(2);
    }
    if (pruned.mutated && !dryRun) {
      const saved = saveScopeRetentionLedger({
        ledgerPath,
        ledger: pruned.ledger,
      });
      if (!saved.ok) {
        console.error(saved.reason);
        process.exit(2);
      }
      for (const k of pruned.prunedScopeKeys) {
        deletions.push({
          path: `ledger:${k}`,
          reason: "terminal scope retention authority no longer required",
        });
      }
    }
  }

  fs.writeFileSync(
    out,
    formatDeletionReport(deletions, dryRun, {
      authoritative: true,
      failClosed: false,
      candidates,
      deletions: deletions.length,
      capabilityClasses: documentedRetentionCapabilityClasses(),
    }),
  );
}

function cmdResticPruneGate(args: string[]): void {
  const gate = mayResticForgetPrune({
    repositoryConfigured: args.includes("--repository-ok"),
    passwordConfigured: args.includes("--password-ok"),
    maintenanceLockHeld: args.includes("--lock-held"),
    repositoryIntegrityOk: args.includes("--integrity-ok"),
    successfulBackupExists: args.includes("--backup-ok"),
  });
  if (!gate.allowed) {
    console.error(gate.reason);
    process.exit(2);
  }
  process.stdout.write("restic-prune-gate=ok\n");
}

function cmdTemporalUpgradePlan(args: string[]): void {
  if (argValue(args, "--steps") || argValue(args, "--hops-json")) {
    console.error(
      "multi-hop --steps/--hops-json removed; one invocation = one patch/minor hop",
    );
    process.exit(2);
  }
  const serverImage = argValue(args, "--server-image");
  const adminToolsImage = argValue(args, "--admin-tools-image");
  const plan = planTemporalUpgradePath({
    observedCurrent: requireArg(args, "--observed"),
    declaredCurrent: requireArg(args, "--declared"),
    target: requireArg(args, "--target"),
    ...(serverImage ? { targetServerImageRef: serverImage } : {}),
    ...(adminToolsImage ? { targetAdminToolsImageRef: adminToolsImage } : {}),
  });
  if (!plan.ok) {
    console.error(plan.reason);
    process.exit(2);
  }
  process.stdout.write(`${JSON.stringify(plan)}\n`);
}

function cmdProveSourceIdentity(args: string[]): void {
  const independentExpected = argValue(args, "--independent-expected-sha");
  const result = proveCandidateMatchesSource({
    candidateSha: requireArg(args, "--candidate-sha"),
    sourceRoot: requireArg(args, "--source"),
    ...(independentExpected ? { independentExpectedSha: independentExpected } : {}),
  });
  process.stdout.write(`${JSON.stringify(result)}\n`);
  if (!result.ok) {
    process.exit(2);
  }
}

function cmdWriteReleaseManifest(args: string[]): void {
  const releaseRoot = requireArg(args, "--release-root");
  const installedAt = argValue(args, "--installed-at") ?? new Date().toISOString();
  const manifest = buildReleaseManifest({
    releaseSha: requireArg(args, "--release-sha"),
    sourceIdentity: requireArg(args, "--source-identity"),
    installedAtUtc: installedAt,
    releaseRoot,
  });
  const written = writeReleaseManifest(releaseRoot, manifest);
  process.stdout.write(`${written}\n`);
}

function cmdVerifyRelease(args: string[]): void {
  const expectedSha = argValue(args, "--expected-sha");
  const result = verifyExistingReleaseContents({
    releaseRoot: requireArg(args, "--release-root"),
    ...(expectedSha ? { expectedSha } : {}),
  });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(2);
  }
  process.stdout.write("verify-release=ok\n");
}

function cmdDecideReleaseReuse(args: string[]): void {
  const result = decideReleaseReuse({
    existingReleaseRoot: requireArg(args, "--existing"),
    sourceRoot: requireArg(args, "--source"),
    candidateSha: requireArg(args, "--candidate-sha"),
  });
  if (result.action === "fail") {
    console.error(result.reason);
    process.exit(2);
  }
  process.stdout.write("reuse=ok\n");
}

interface ExecutionJsonEntry {
  workflowId: string;
  runId: string;
  status: "open" | "closed";
  closedAtUtc?: string | null;
  historyFile: string;
  workflowType?: string;
}

function finalizeProtectedScopesDoc(input: {
  namespace: string;
  nowUtc: string;
  mappings: ReturnType<typeof mapExecutionToScopeKey>[];
  histories: string[];
  ledgerPath?: string;
}): ProtectedScopesDocumentV1 | { ok: false; reason: string } {
  const withHistory = input.mappings.map((mapping, i) => ({
    mapping,
    historyJson: input.histories[i]!,
  }));
  const derived = deriveCommitAuthorityFromHistories(withHistory);
  if (!derived.ok) {
    return { ok: false, reason: derived.reason };
  }
  const enriched = applyCommitAuthorityToMappings(
    input.mappings,
    derived.byScope,
  );
  const built = buildProtectedScopesFromMappings(enriched);
  if (!built.ok) {
    return { ok: false, reason: built.reason };
  }

  // Build source identity map for ledger updates (unambiguous only).
  // sourceFirstExecutionRunId MUST be the canonical SOURCE first-run id —
  // never the CommitTask execution's own runId.
  const sourceByScope = new Map<
    string,
    {
      sourceWorkflowId: string;
      sourceFirstExecutionRunId: string;
      observedExecutionIdentities: string[];
    }
  >();
  for (const m of enriched) {
    if (!m.ok) continue;
    const identity = `${m.temporalWorkflowId}/${m.runId}`;
    const prev = sourceByScope.get(m.scopeKey);
    if (prev) {
      if (prev.sourceWorkflowId !== m.scopeWorkflowId) {
        return {
          ok: false,
          reason: `contradictory sourceWorkflowId for ledger scope ${m.scopeKey}`,
        };
      }
      if (prev.sourceFirstExecutionRunId !== m.sourceFirstExecutionRunId) {
        return {
          ok: false,
          reason: `contradictory sourceFirstExecutionRunId for ledger scope ${m.scopeKey}`,
        };
      }
      if (!prev.observedExecutionIdentities.includes(identity)) {
        prev.observedExecutionIdentities.push(identity);
      }
      continue;
    }
    sourceByScope.set(m.scopeKey, {
      sourceWorkflowId: m.scopeWorkflowId,
      sourceFirstExecutionRunId: m.sourceFirstExecutionRunId,
      observedExecutionIdentities: [identity],
    });
  }

  const obs = observationsFromProtectedBuild({
    namespace: input.namespace,
    openScopes: built.openScopes,
    closedScopes: built.closedScopes,
    sourceByScope,
    evidenceByScope: derived.byScope,
  });
  if (!obs.ok) {
    return { ok: false, reason: obs.reason };
  }

  let ledgerDoc = emptyScopeRetentionLedger({
    namespace: input.namespace,
    updatedAtUtc: input.nowUtc,
  });
  if (input.ledgerPath) {
    const loaded = loadScopeRetentionLedgerOrEmpty({
      ledgerPath: input.ledgerPath,
      namespace: input.namespace,
      nowUtc: input.nowUtc,
    });
    if (!loaded.ok) {
      return { ok: false, reason: loaded.reason };
    }
    ledgerDoc = loaded.ledger;
  }

  const updated = updateLedgerFromAuthoritativeObservations({
    previous: ledgerDoc,
    namespace: input.namespace,
    observedAtUtc: input.nowUtc,
    observations: obs.observations,
  });
  if (!updated.ok) {
    return { ok: false, reason: updated.reason };
  }
  if (input.ledgerPath) {
    const saved = saveScopeRetentionLedger({
      ledgerPath: input.ledgerPath,
      ledger: updated.ledger,
    });
    if (!saved.ok) {
      return { ok: false, reason: saved.reason };
    }
  }

  const merged = mergeProtectedScopesWithLedger({
    namespace: input.namespace,
    nowUtc: input.nowUtc,
    temporalOpenScopes: built.openScopes,
    temporalClosedScopes: built.closedScopes,
    ledger: updated.ledger,
  });
  if (!merged.ok) {
    return { ok: false, reason: merged.reason };
  }

  return {
    schemaVersion: PROTECTED_SCOPES_SCHEMA_VERSION,
    generatedAtUtc: input.nowUtc,
    namespace: input.namespace,
    authority: "temporal-enumeration",
    openScopes: merged.openScopes,
    closedScopes: merged.closedScopes,
    temporalLookupAmbiguous: false,
    nowUtc: input.nowUtc,
    retainedScopeKeysForGc: merged.retainedScopeKeysForGc,
  };
}

function cmdBuildProtectedScopes(args: string[]): void {
  const namespace = requireArg(args, "--namespace");
  const out = requireArg(args, "--out");
  const fakePath = argValue(args, "--fake-admin");
  const ledgerPath = argValue(args, "--ledger");
  const nowUtc = argValue(args, "--now-utc") ?? new Date().toISOString();

  if (fakePath) {
    const fake = JSON.parse(fs.readFileSync(fakePath, "utf8")) as {
      open?: {
        workflowId: string;
        runId?: string;
        scopeKey?: string;
        closedAtUtc?: string;
      }[];
      closed?: {
        workflowId: string;
        runId?: string;
        scopeKey?: string;
        closedAtUtc?: string;
      }[];
      histories?: Record<string, string>;
    };
    const mappings: ReturnType<typeof mapExecutionToScopeKey>[] = [];
    const histories: string[] = [];
    for (const e of fake.open ?? []) {
      if (e.scopeKey) {
        // Test-only shortcut: synthetic mapping without history cannot derive
        // commit authority — leave commit hold false (no ReadyForCommit proof).
        mappings.push({
          ok: true,
          scopeKey: e.scopeKey,
          requestCorrelationId: "fake",
          workflowId: e.workflowId,
          runId: e.runId ?? "fake-run",
          sourceFirstExecutionRunId: e.runId ?? "fake-run",
          status: "open",
          closedAtUtc: null,
          commitAuthorityRequired: false,
          commitAuthorityEvidence: "none",
          workflowType: "RunTaskWorkflow",
          temporalWorkflowId: e.workflowId,
          scopeWorkflowId: e.workflowId,
        });
        histories.push(
          JSON.stringify({
            events: [
              {
                workflowExecutionStartedEventAttributes: {
                  workflowType: { name: "RunTaskWorkflow" },
                  input: {
                    payloads: [
                      {
                        data: Buffer.from(
                          JSON.stringify({
                            repositoryKey: "fake",
                            taskKey: "fake",
                            baseRevision: "a".repeat(40),
                            requestCorrelationId: "fake",
                            orchestrationPolicyVersion: "1.0.0",
                            policyVersion: "1.0.0",
                          }),
                        ).toString("base64"),
                      },
                    ],
                  },
                },
              },
            ],
          }),
        );
        continue;
      }
      const runId = e.runId ?? "fake-run";
      const history =
        fake.histories?.[`${e.workflowId}/${runId}`] ??
        fake.histories?.[e.workflowId];
      if (!history) {
        console.error(`missing history for fake open ${e.workflowId}`);
        process.exit(2);
      }
      mappings.push(
        mapExecutionToScopeKey({
          namespace,
          workflowId: e.workflowId,
          runId,
          status: "open",
          historyJson: history,
        }),
      );
      histories.push(history);
    }
    for (const e of fake.closed ?? []) {
      if (e.scopeKey) {
        if (!e.closedAtUtc || !Number.isFinite(Date.parse(e.closedAtUtc))) {
          console.error(
            `closed fake execution ${e.workflowId} missing/malformed closedAtUtc`,
          );
          process.exit(2);
        }
        mappings.push({
          ok: true,
          scopeKey: e.scopeKey,
          requestCorrelationId: "fake",
          workflowId: e.workflowId,
          runId: e.runId ?? "fake-run",
          sourceFirstExecutionRunId: e.runId ?? "fake-run",
          status: "closed",
          closedAtUtc: e.closedAtUtc,
          commitAuthorityRequired: false,
          commitAuthorityEvidence: "none",
          workflowType: "RunTaskWorkflow",
          temporalWorkflowId: e.workflowId,
          scopeWorkflowId: e.workflowId,
        });
        histories.push(
          JSON.stringify({
            events: [
              {
                workflowExecutionStartedEventAttributes: {
                  workflowType: { name: "RunTaskWorkflow" },
                  input: {
                    payloads: [
                      {
                        data: Buffer.from(
                          JSON.stringify({
                            repositoryKey: "fake",
                            taskKey: "fake",
                            baseRevision: "a".repeat(40),
                            requestCorrelationId: "fake",
                            orchestrationPolicyVersion: "1.0.0",
                            policyVersion: "1.0.0",
                          }),
                        ).toString("base64"),
                      },
                    ],
                  },
                },
              },
              {
                workflowExecutionCompletedEventAttributes: {
                  result: {
                    payloads: [
                      {
                        data: Buffer.from(
                          JSON.stringify({
                            outcome: "cancelled",
                            executionScopeKey: e.scopeKey,
                            taskKey: "fake",
                            requestCorrelationId: "fake",
                            attempts: 0,
                          }),
                        ).toString("base64"),
                      },
                    ],
                  },
                },
              },
            ],
          }),
        );
        continue;
      }
      const runId = e.runId ?? "fake-run";
      const history =
        fake.histories?.[`${e.workflowId}/${runId}`] ??
        fake.histories?.[e.workflowId];
      if (!history) {
        console.error(`missing history for fake closed ${e.workflowId}`);
        process.exit(2);
      }
      if (!e.closedAtUtc || !Number.isFinite(Date.parse(e.closedAtUtc))) {
        console.error(
          `closed fake execution ${e.workflowId} missing/malformed closedAtUtc`,
        );
        process.exit(2);
      }
      mappings.push(
        mapExecutionToScopeKey({
          namespace,
          workflowId: e.workflowId,
          runId,
          status: "closed",
          historyJson: history,
          closedAtUtc: e.closedAtUtc,
        }),
      );
      histories.push(history);
    }
    const doc = finalizeProtectedScopesDoc({
      namespace,
      nowUtc,
      mappings,
      histories,
      ...(ledgerPath ? { ledgerPath } : {}),
    });
    if ("ok" in doc && doc.ok === false) {
      console.error(doc.reason);
      process.exit(2);
    }
    fs.writeFileSync(out, `${JSON.stringify(doc, null, 2)}\n`);
    return;
  }

  const corpusDir = requireArg(args, "--corpus-dir");
  const executions = JSON.parse(
    fs.readFileSync(requireArg(args, "--executions-json"), "utf8"),
  ) as ExecutionJsonEntry[];
  if (!Array.isArray(executions)) {
    throw new Error("--executions-json must be a JSON array");
  }
  const mappings: ReturnType<typeof mapExecutionToScopeKey>[] = [];
  const histories: string[] = [];
  for (const entry of executions) {
    if (entry.status === "closed") {
      if (
        !entry.closedAtUtc ||
        !Number.isFinite(Date.parse(entry.closedAtUtc))
      ) {
        throw new Error(
          `closed execution ${entry.workflowId}/${entry.runId} missing/malformed closedAtUtc`,
        );
      }
    } else if (entry.closedAtUtc) {
      throw new Error(
        `open execution ${entry.workflowId}/${entry.runId} must not carry closedAtUtc`,
      );
    }
    const historyJson = fs.readFileSync(
      path.join(corpusDir, entry.historyFile),
      "utf8",
    );
    mappings.push(
      mapExecutionToScopeKey({
        namespace,
        workflowId: entry.workflowId,
        runId: entry.runId,
        status: entry.status,
        historyJson,
        ...(entry.status === "closed"
          ? { closedAtUtc: entry.closedAtUtc! }
          : { closedAtUtc: null }),
        ...(entry.workflowType ? { workflowType: entry.workflowType } : {}),
      }),
    );
    histories.push(historyJson);
  }
  const doc = finalizeProtectedScopesDoc({
    namespace,
    nowUtc,
    mappings,
    histories,
    ...(ledgerPath ? { ledgerPath } : {}),
  });
  if ("ok" in doc && doc.ok === false) {
    console.error(doc.reason);
    process.exit(2);
  }
  fs.writeFileSync(out, `${JSON.stringify(doc, null, 2)}\n`);
}

function cmdParsePollerPresence(): void {
  let data = "";
  process.stdin.setEncoding("utf8");
  process.stdin.on("data", (c) => {
    data += c;
  });
  process.stdin.on("end", () => {
    const r = taskQueueHasMatchingPoller(data);
    if (!r.ok) {
      console.error(r.reason);
      process.exit(2);
    }
    process.stdout.write(
      `${JSON.stringify({ present: r.present, pollerCount: r.pollerCount })}\n`,
    );
    process.exit(r.present ? 0 : 1);
  });
}

function cmdDigestWorkflowBundle(args: string[]): void {
  const candidateRoot = requireArg(args, "--candidate-root");
  process.stdout.write(`${digestWorkflowBundle(candidateRoot)}\n`);
}

function cmdAssertRunningImage(args: string[]): void {
  const r = assertRunningImageIsTarget({
    observedImageId: requireArg(args, "--observed"),
    targetImageId: requireArg(args, "--target"),
  });
  if (!r.ok) {
    console.error(r.reason);
    process.exit(2);
  }
}

function cmdWriteRuntimeImagesEnv(args: string[]): void {
  const out = requireArg(args, "--out");
  const body = formatRuntimeImagesEnv({
    serverImageRef: requireArg(args, "--server"),
    adminToolsImage: requireArg(args, "--admin-tools"),
  });
  const tmp = `${out}.tmp`;
  fs.writeFileSync(tmp, body, { mode: 0o644 });
  fs.renameSync(tmp, out);
}

function cmdParseRuntimeImagesEnv(args: string[]): void {
  const parsed = parseRuntimeImagesEnv(
    fs.readFileSync(requireArg(args, "--file"), "utf8"),
  );
  process.stdout.write(`${JSON.stringify(parsed)}\n`);
}

function cmdBackupAgeHours(args: string[]): void {
  const ts = fs.readFileSync(requireArg(args, "--timestamp-file"), "utf8").trim();
  const ageMs = Date.now() - Date.parse(ts);
  const hours = ageMs / (3600 * 1000);
  process.stdout.write(`${hours}\n`);
}

function cmdAssertBackupFresh(args: string[]): void {
  const age = Number(requireArg(args, "--age-hours"));
  const max = Number(argValue(args, "--max-hours") ?? "24");
  if (!Number.isFinite(age) || age > max || rpoBreached(age)) {
    process.exit(2);
  }
}

function cmdAssertPostgresMajor(args: string[]): void {
  refusePostgresMajorUpgrade({
    observedMajor: Number(requireArg(args, "--observed")),
    targetMajor: Number(requireArg(args, "--target")),
  });
}

function cmdAssertRpoSchedule(args: string[]): void {
  const r = backupScheduleSatisfiesRpo({
    calendarIntervalHours: Number(requireArg(args, "--interval-hours")),
    randomizedDelaySec: Number(requireArg(args, "--jitter-sec")),
    rpoHours: Number(argValue(args, "--rpo-hours") ?? "24"),
  });
  if (!r.ok) {
    console.error(`RPO schedule unbound: maxGapHours=${r.maxGapHours}`);
    process.exit(2);
  }
  process.stdout.write(`rpo_schedule_ok maxGapHours=${r.maxGapHours}\n`);
}

function cmdQuiesceProve(args: string[]): void {
  // Deterministic fake controller for tests via JSON state file.
  const stateFile = requireArg(args, "--state-file");
  const deadlineMs = Number(argValue(args, "--deadline-ms") ?? "50");
  const state = JSON.parse(fs.readFileSync(stateFile, "utf8")) as {
    active: Record<string, boolean>;
    refuseStop?: string[];
  };
  const controller: ServiceController = {
    isActive(unit) {
      return Boolean(state.active[unit]);
    },
    stop(unit) {
      if (state.refuseStop?.includes(unit)) {
        return { ok: false, error: "refuse stop" };
      }
      state.active[unit] = false;
      fs.writeFileSync(stateFile, `${JSON.stringify(state)}\n`);
      return { ok: true };
    },
    start(unit) {
      state.active[unit] = true;
      fs.writeFileSync(stateFile, `${JSON.stringify(state)}\n`);
      return { ok: true };
    },
    sleepMs() {
      /* no-op for unit-speed */
    },
  };
  const units = (argValue(args, "--units") ?? "").split(",").filter(Boolean);
  const result = quiesceUnits({ controller, units, deadlineMs, pollMs: 1 });
  if (!result.ok) {
    // leave state for inspection
    console.error(result.reason);
    process.exit(2);
  }
  fs.writeFileSync(
    requireArg(args, "--captured-out"),
    `${JSON.stringify(result.units)}\n`,
  );
}

function cmdVerifyRetentionLedger(args: string[]): void {
  const ledgerPath = requireArg(args, "--ledger");
  const raw = JSON.parse(fs.readFileSync(ledgerPath, "utf8"));
  const v = verifyScopeRetentionLedger(raw);
  if (!v.ok) {
    console.error(v.reason);
    process.exit(2);
  }
  process.stdout.write("retention-ledger=ok\n");
}

function cmdWriteEmptyRetentionLedger(args: string[]): void {
  const out = requireArg(args, "--out");
  const namespace = requireArg(args, "--namespace");
  const nowUtc = argValue(args, "--now-utc") ?? new Date().toISOString();
  const ledger = emptyScopeRetentionLedger({ namespace, updatedAtUtc: nowUtc });
  const saved = saveScopeRetentionLedger({ ledgerPath: out, ledger });
  if (!saved.ok) {
    console.error(saved.reason);
    process.exit(2);
  }
  process.stdout.write(`${out}\n`);
}

function cmdVerifyCapabilityLayout(args: string[]): void {
  const capRoot = requireArg(args, "--cap-root");
  const stageCap = requireArg(args, "--stage-cap");
  if (!fs.existsSync(capRoot) || !fs.existsSync(stageCap)) {
    console.error("cap-root or stage-cap missing");
    process.exit(2);
  }
  const walkRel = (root: string): Set<string> => {
    const out = new Set<string>();
    const walk = (dir: string, base: string) => {
      for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
        const abs = path.join(dir, ent.name);
        if (ent.isSymbolicLink()) {
          throw new Error(`symlink rejected: ${path.relative(base, abs)}`);
        }
        if (ent.isDirectory()) walk(abs, base);
        else if (ent.isFile()) {
          out.add(path.relative(base, abs).split(path.sep).join("/"));
        }
      }
    };
    walk(root, root);
    return out;
  };
  const expected = walkRel(stageCap);
  const actual = walkRel(capRoot);
  for (const rel of expected) {
    if (!actual.has(rel)) {
      console.error(`missing after stage: ${rel}`);
      process.exit(2);
    }
  }
  for (const rel of actual) {
    if (!expected.has(rel)) {
      console.error(`stale file not in backup: ${rel}`);
      process.exit(2);
    }
  }
  process.stdout.write("capability-layout=exact\n");
}

function cmdVerifyGitRestoreIdentity(args: string[]): void {
  const repo = requireArg(args, "--repo");
  const metaPath = requireArg(args, "--meta");
  const targetRef = requireArg(args, "--target-ref");
  const meta = JSON.parse(fs.readFileSync(metaPath, "utf8")) as {
    repositoryType?: string;
    gitDirRelative?: string;
  };
  const revParse = spawnSync("git", ["-C", repo, "rev-parse", "--git-dir"], {
    encoding: "utf8",
  });
  if (revParse.status !== 0) {
    console.error(revParse.stderr || "git rev-parse failed");
    process.exit(2);
  }
  const fsck = spawnSync("git", ["-C", repo, "fsck"], { encoding: "utf8" });
  if (fsck.status !== 0) {
    console.error(fsck.stderr || "git fsck failed");
    process.exit(2);
  }
  const target = spawnSync(
    "git",
    ["-C", repo, "rev-parse", `${targetRef}^{commit}`],
    { encoding: "utf8" },
  );
  if (target.status !== 0) {
    console.error(`target ref unresolved: ${targetRef}`);
    process.exit(2);
  }
  if (meta.repositoryType === "non-bare" && meta.gitDirRelative === ".git") {
    if (!fs.existsSync(path.join(repo, ".git"))) {
      console.error("expected non-bare .git missing");
      process.exit(2);
    }
  }
  process.stdout.write(
    `${JSON.stringify({
      ok: true,
      targetRef,
      commit: target.stdout.trim(),
      repositoryType: meta.repositoryType ?? "unknown",
    })}\n`,
  );
}

function cmdRestorePriorActive(args: string[]): void {
  const stateFile = requireArg(args, "--state-file");
  const captured = JSON.parse(
    fs.readFileSync(requireArg(args, "--captured"), "utf8"),
  ) as { unit: string; wasActive: boolean }[];
  const state = JSON.parse(fs.readFileSync(stateFile, "utf8")) as {
    active: Record<string, boolean>;
  };
  const controller: ServiceController = {
    isActive(unit) {
      return Boolean(state.active[unit]);
    },
    stop() {
      return { ok: true };
    },
    start(unit) {
      state.active[unit] = true;
      fs.writeFileSync(stateFile, `${JSON.stringify(state)}\n`);
      return { ok: true };
    },
  };
  const r = restorePriorActiveServices({ controller, units: captured });
  if (!r.ok) {
    console.error(r.reason);
    process.exit(2);
  }
  process.stdout.write(`${JSON.stringify(state.active)}\n`);
}

function main(): void {
  const [cmd, ...args] = process.argv.slice(2);
  try {
    switch (cmd) {
      case "lock-acquire":
        return cmdLockAcquire(args);
      case "lock-release":
        return cmdLockRelease(args);
      case "lock-fallback-allowed":
        return cmdLockFallbackAllowed(args);
      case "transaction-acquire":
        return cmdTransactionAcquire(args);
      case "transaction-renew":
        return cmdTransactionRenew(args);
      case "transaction-release":
        return cmdTransactionRelease(args);
      case "validate-restore-compatibility":
        return cmdValidateRestoreCompatibility(args);
      case "validate-authority-evidence":
        return cmdValidateAuthorityEvidence(args);
      case "sha256-file":
        return cmdSha256File(args);
      case "backup-manifest":
        return cmdBackupManifest(args);
      case "verify-manifest":
        return cmdVerifyManifest(args);
      case "verify-restore-staging":
        return cmdVerifyRestoreStaging(args);
      case "restic-latest-snapshot":
        return cmdResticLatestSnapshot();
      case "acquire-live-corpus":
        return cmdAcquireLiveCorpus(args);
      case "replay-gate":
        return cmdReplayGate(args);
      case "validate-attestation":
        return cmdValidateAttestation(args);
      case "prove-source-identity":
        return cmdProveSourceIdentity(args);
      case "write-release-manifest":
        return cmdWriteReleaseManifest(args);
      case "verify-release":
        return cmdVerifyRelease(args);
      case "decide-release-reuse":
        return cmdDecideReleaseReuse(args);
      case "build-protected-scopes":
        return cmdBuildProtectedScopes(args);
      case "verify-retention-ledger":
        return cmdVerifyRetentionLedger(args);
      case "write-empty-retention-ledger":
        return cmdWriteEmptyRetentionLedger(args);
      case "verify-capability-layout":
        return cmdVerifyCapabilityLayout(args);
      case "verify-git-restore-identity":
        return cmdVerifyGitRestoreIdentity(args);
      case "digest-workflow-bundle":
        return cmdDigestWorkflowBundle(args);
      case "retention-plan":
      case "retention-execute":
        return cmdRetentionExecute(args);
      case "restic-prune-gate":
        return cmdResticPruneGate(args);
      case "temporal-upgrade-plan":
        return cmdTemporalUpgradePlan(args);
      case "assert-running-image":
        return cmdAssertRunningImage(args);
      case "write-runtime-images-env":
        return cmdWriteRuntimeImagesEnv(args);
      case "parse-runtime-images-env":
        return cmdParseRuntimeImagesEnv(args);
      case "backup-age-hours":
        return cmdBackupAgeHours(args);
      case "assert-backup-fresh":
        return cmdAssertBackupFresh(args);
      case "assert-postgres-major":
        return cmdAssertPostgresMajor(args);
      case "assert-rpo-schedule":
        return cmdAssertRpoSchedule(args);
      case "quiesce-prove":
        return cmdQuiesceProve(args);
      case "restore-prior-active":
        return cmdRestorePriorActive(args);
      case "parse-poller-presence":
        return cmdParsePollerPresence();
      default:
        console.error(`unknown command: ${cmd}`);
        process.exit(2);
    }
  } catch (e) {
    console.error(e instanceof Error ? e.message : e);
    process.exit(2);
  }
}

main();
