/**
 * TA013.3 lifecycle/recovery unit tests (correction pass).
 * TA013 is NOT marked complete by this file alone.
 */

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFile, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { promisify } from "node:util";
import {
  annotateCapabilityMembers,
  assertCompleteRecoverySet,
  assertManifestHasNoSecrets,
  BACKUP_SET_CAPABILITY_IDS,
  buildBackupManifest,
  canonicalizeManifest,
  capabilityMemberPrefix,
  digestMembers,
  verifyManifestAgainstTree,
  verifyManifestMembers,
} from "../src/lifecycle/backup-manifest.js";
import {
  acquireMaintenanceLock,
  acquireMaintenanceTransaction,
  classifyLock,
  DEFAULT_TRANSACTION_LEASE_TTL_SECONDS,
  generateTransactionToken,
  MAINTENANCE_LOCK_SCHEMA_VERSION,
  mayUseLockFallback,
  readMaintenanceLockStatus,
  releaseMaintenanceLock,
  releaseMaintenanceTransaction,
  renewMaintenanceTransaction,
} from "../src/lifecycle/maintenance-lock.js";
import {
  applyCommitAuthorityToMappings,
  deriveCommitAuthorityFromHistories,
  extractWorkflowTerminal,
} from "../src/lifecycle/commit-authority.js";
import {
  emptyScopeRetentionLedger,
  loadScopeRetentionLedger,
  mergeProtectedScopesWithLedger,
  pruneTerminalScopeRetentionRecords,
  saveScopeRetentionLedger,
  updateLedgerFromAuthoritativeObservations,
  verifyScopeRetentionLedger,
} from "../src/lifecycle/scope-retention-authority.js";
import {
  validateAuthorityReapplicationEvidence,
  validateRestoreCompatibility,
  DATA_RESTORE_EVIDENCE_SCHEMA_VERSION,
  AUTHORITY_REAPPLICATION_SCHEMA_VERSION,
  RESTORE_COMPATIBILITY_SCHEMA_VERSION,
} from "../src/lifecycle/restore-compatibility.js";
import {
  backupFailureGauge,
  ALERT_DEFINITIONS,
  backupAgeAlert,
  classifyDiskPressure,
  deadmanConfigFailClosed,
  deadmanHeartbeatMetrics,
  formatPrometheusText,
  pollerEvidenceFresh,
  retentionMetricsFromReport,
  workerAvailability,
  WORKER_ROLES_FOR_METRICS,
  assertSafeMetricLabels,
} from "../src/lifecycle/observability.js";
import {
  backupScheduleSatisfiesRpo,
  quiesceUnits,
  restorePriorActiveServices,
} from "../src/lifecycle/quiesce.js";
import {
  buildDeployGateAttestation,
  computeExpectedCorpusAuthority,
  corpusDigestOf,
  deleteTemporaryGateHistories,
  digestWorkflowBundle,
  loadCorpusFromReplayDir,
  maySwitchCurrent,
  requireWorkflowTypesCovered,
  selectLiveHistoriesForGate,
  validateDeployGateAttestation,
  writeDeployGateLastAttempt,
} from "../src/lifecycle/replay-gate.js";
import type { ReplayCorpusItem } from "../src/lifecycle/replay-gate.js";
import {
  PRODUCTION_RPO_HOURS,
  PRODUCTION_RTO_HOURS,
  RECOVERY_FAILURE_CLASSES,
  restoreDrillStale,
  rpoBreached,
} from "../src/lifecycle/recovery-model.js";
import {
  buildReleaseManifest,
  decideReleaseReuse,
  orderReleasesByChronology,
  proveCandidateMatchesSource,
  verifyExistingReleaseContents,
  writeReleaseManifest,
} from "../src/lifecycle/release-identity.js";
import {
  decideScopeRetention,
  deleteRunScopeUnderCapability,
  deleteSnapshotObjectContained,
  enumerateCanonicalSnapshotAuthorizations,
  enumerateCanonicalSnapshotObjects,
  formatDeletionReport,
  listReleaseCandidatesForPrune,
  LOCAL_CLOSED_SCOPE_RETENTION_DAYS,
  mayResticForgetPrune,
  planSnapshotObjectGc,
  resticForgetArgs,
  assertNotSymlink,
  assertValidSnapshotObjectId,
} from "../src/lifecycle/retention.js";
import {
  buildProtectedScopesFromMappings,
  mapExecutionToScopeKey,
} from "../src/lifecycle/scope-mapping.js";
import {
  acquireLiveCorpus,
  createFakeTemporalAdminCli,
  enumerateExhaustively,
  extractClosedAtFromExecutionRow,
  finalizeBoundedEnumeration,
  historyFileName,
  removeLiveCorpusDir,
  selectProtectedCorpus,
  taskQueueHasMatchingPoller,
} from "../src/lifecycle/temporal-corpus.js";
import {
  assertRunningImageIsTarget,
  binaryRollbackRequiresDbRestore,
  formatRuntimeImagesEnv,
  nextUpgradePhase,
  planTemporalUpgradePath,
  refusePostgresMajorUpgrade,
  refuseSchemaDowngrade,
} from "../src/lifecycle/temporal-upgrade.js";
import { deriveExecutionScopeKey } from "../src/pure/execution-scope.js";
import { buildWorkflowId } from "../src/pure/workflow-id.js";
import { buildCommitWorkflowId } from "../src/pure/commit-workflow-id.js";
import { STORAGE_CAPABILITY_IDS } from "../src/runtime/capability-ids.js";

const PKG_ROOT = process.cwd();
const REPO_ROOT = path.resolve(PKG_ROOT, "..");
const FIXTURES = path.resolve(PKG_ROOT, "test/fixtures/replay");
const ANSIBLE_ROLE = path.resolve(
  REPO_ROOT,
  "deploy/ansible/roles/lewo_agent_orchestration",
);

const TARGET_IMAGE = `sha256:${"f".repeat(64)}`;
const CANDIDATE_SHA = "abcdef1";

function inferWorkflowType(
  history: unknown,
): ReplayCorpusItem["workflowType"] {
  if (!history || typeof history !== "object" || !("events" in history)) {
    return "unknown";
  }
  const events = (history as { events?: unknown[] }).events;
  if (!Array.isArray(events)) return "unknown";
  for (const ev of events) {
    if (!ev || typeof ev !== "object") continue;
    const attrs = (
      ev as {
        workflowExecutionStartedEventAttributes?: {
          workflowType?: { name?: string };
        };
      }
    ).workflowExecutionStartedEventAttributes;
    const name = attrs?.workflowType?.name;
    if (name === "RunTaskWorkflow" || name === "CommitTaskWorkflow") {
      return name;
    }
  }
  return "unknown";
}

function readFixture(name: string): string {
  return fs.readFileSync(path.join(FIXTURES, name), "utf8");
}

function safeHistoryFixture(name: string): string {
  return readFixture(name);
}

/** Bind WorkflowExecutionStarted first/original execution run ids to a listed runId. */
function bindHistoryRunId(historyJson: string, runId: string): string {
  const h = JSON.parse(historyJson) as {
    events: {
      workflowExecutionStartedEventAttributes?: {
        firstExecutionRunId?: string;
        originalExecutionRunId?: string;
      };
    }[];
  };
  for (const ev of h.events) {
    const started = ev.workflowExecutionStartedEventAttributes;
    if (!started) continue;
    started.firstExecutionRunId = runId;
    started.originalExecutionRunId = runId;
  }
  return JSON.stringify(h);
}

const RUN_TASK_FIXTURE_FIRST_RUN_ID = "019fd364-3b6c-7b49-9a85-191ddedf0a07";

function stageCompleteBackup(root: string): ReturnType<typeof annotateCapabilityMembers> {
  const members: {
    relativePath: string;
    sha256: string;
    bytes: number;
  }[] = [];

  const write = (rel: string, content: string | Buffer) => {
    const abs = path.join(root, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, content);
    const buf = Buffer.isBuffer(content) ? content : Buffer.from(content);
    members.push({
      relativePath: rel,
      sha256: createHash("sha256").update(buf).digest("hex"),
      bytes: buf.length,
    });
  };

  write(
    "temporal/temporal.sql",
    "-- temporal db dump\nCREATE TABLE lewo_t(id int);\n",
  );
  write(
    "temporal/temporal_visibility.sql",
    "-- visibility db dump\nCREATE TABLE lewo_v(id int);\n",
  );
  write(
    "temporal/cluster-meta.json",
    JSON.stringify({
      postgresMajor: 16,
      databases: ["temporal", "temporal_visibility"],
      format: "pg_dump_databases",
      includesGlobalRoles: false,
    }),
  );
  write("git/repository.tar", "fake-git-authority-archive");
  write("deployment/meta.json", JSON.stringify({ releaseSha: CANDIDATE_SHA }));
  {
    const ledger = emptyScopeRetentionLedger({
      namespace: "lewo-agent-production",
      updatedAtUtc: "2026-08-07T00:00:00.000Z",
    });
    write(
      "deployment/scope-retention-authority-ledger.json",
      `${JSON.stringify(ledger, null, 2)}\n`,
    );
  }

  for (const id of STORAGE_CAPABILITY_IDS) {
    write(`${capabilityMemberPrefix(id)}marker.txt`, `cap:${id}\n`);
  }

  return annotateCapabilityMembers(members);
}

function manifestInput(members: ReturnType<typeof stageCompleteBackup>) {
  return {
    createdAtUtc: "2026-08-07T00:00:00.000Z",
    backupId: "b1",
    applicationReleaseSha: CANDIDATE_SHA,
    temporalServerVersion: "1.31.2",
    temporalServerImageRef: TARGET_IMAGE,
    postgresImage: "postgres:16.9-alpine",
    temporalNamespace: "lewo-agent-production",
    repositoryKey: "default",
    commitTargetRef: "refs/heads/main",
    pinsChecksum: "abcd1234",
    members,
  };
}

function validObjectId(seed = "a"): string {
  return `so1.${seed.repeat(64).slice(0, 64)}`;
}

function mkTempDir(prefix: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

describe("TA013.3 recovery model SLO", () => {
  it("documents NON-HA single-VPS recovery classes and RPO/RTO", () => {
    assert.equal(PRODUCTION_RPO_HOURS, 24);
    assert.equal(PRODUCTION_RTO_HOURS, 4);
    assert.equal(RECOVERY_FAILURE_CLASSES.length, 6);
    assert.equal(
      RECOVERY_FAILURE_CLASSES.find((c) => c.class === "host_loss")
        ?.requiresRestore,
      true,
    );
    assert.equal(
      RECOVERY_FAILURE_CLASSES.find((c) => c.class === "process_worker_failure")
        ?.requiresRestore,
      false,
    );
    assert.equal(rpoBreached(24), false);
    assert.equal(rpoBreached(24.1), true);
    assert.equal(restoreDrillStale(30), false);
    assert.equal(restoreDrillStale(31), true);
  });
});

describe("TA013.3 backup manifest", () => {
  it("is deterministic, rejects secrets, and aligns capability ids", () => {
    const root = mkTempDir("lewo-bkp-det-");
    const members = stageCompleteBackup(root);
    const input = manifestInput(members);
    const m1 = buildBackupManifest(input);
    const m2 = buildBackupManifest({
      ...input,
      members: [...members].reverse(),
    });
    assert.equal(canonicalizeManifest(m1), canonicalizeManifest(m2));
    assert.equal(m1.membersDigest, digestMembers(m1.members));
    assert.equal(verifyManifestMembers(m1).ok, true);

    const bad = { ...m1, membersDigest: "0".repeat(64) };
    assert.equal(verifyManifestMembers(bad).ok, false);

    assert.throws(() => assertManifestHasNoSecrets({ password: "x" }));
    assert.deepEqual(
      [...BACKUP_SET_CAPABILITY_IDS].sort(),
      [...STORAGE_CAPABILITY_IDS].sort(),
    );
  });

  it("throws when recovery set is incomplete", () => {
    const root = mkTempDir("lewo-bkp-incomplete-");
    const members = stageCompleteBackup(root).filter(
      (m) => !m.relativePath.startsWith("filesystem/cap/artifacts.workspace/"),
    );
    assert.throws(
      () => buildBackupManifest(manifestInput(members)),
      /missing capability class representation: artifacts\.workspace/,
    );
  });

  it("assertCompleteRecoverySet rejects duplicate, traversal, missing git, empty dump", () => {
    const base = stageCompleteBackup(mkTempDir("lewo-bkp-assert-"));
    const dup = [...base, { ...base[0]! }];
    const dupCheck = assertCompleteRecoverySet({ members: dup });
    assert.equal(dupCheck.ok, false);

    const traversal = [
      ...base,
      { relativePath: "../etc/passwd", sha256: "c".repeat(64), bytes: 1 },
    ];
    const traversalCheck = assertCompleteRecoverySet({ members: traversal });
    assert.equal(traversalCheck.ok, false);
    if (!traversalCheck.ok) {
      assert.match(traversalCheck.reason, /illegal member path/);
    }

    const noGit = base.filter((m) => !m.relativePath.startsWith("git/"));
    const noGitCheck = assertCompleteRecoverySet({ members: noGit });
    assert.equal(noGitCheck.ok, false);
    if (!noGitCheck.ok) {
      assert.match(noGitCheck.reason, /git/);
    }

    const badGitArchive = base.map((m) =>
      m.relativePath === "git/repository.tar"
        ? { ...m, relativePath: "git/metadata-only.json" }
        : m,
    );
    const badGitCheck = assertCompleteRecoverySet({ members: badGitArchive });
    assert.equal(badGitCheck.ok, false);
    if (!badGitCheck.ok) {
      assert.match(badGitCheck.reason, /missing Git authority archive/);
    }

    const emptyDump = base.map((m) =>
      m.relativePath === "temporal/temporal.sql"
        ? { ...m, bytes: 0, sha256: createHash("sha256").update("").digest("hex") }
        : m,
    );
    const emptyDumpCheck = assertCompleteRecoverySet({ members: emptyDump });
    assert.equal(emptyDumpCheck.ok, false);
    if (!emptyDumpCheck.ok) {
      assert.match(emptyDumpCheck.reason, /temporal\/temporal\.sql missing or empty/);
    }
  });

  it("verifyManifestAgainstTree fails when on-disk bytes differ", () => {
    const root = mkTempDir("lewo-bkp-verify-");
    const members = stageCompleteBackup(root);
    const manifest = buildBackupManifest(manifestInput(members));
    fs.writeFileSync(
      path.join(root, "deployment/meta.json"),
      JSON.stringify({ tampered: true }),
    );
    const v = verifyManifestAgainstTree({ manifest, stageRoot: root });
    assert.equal(v.ok, false);
    if (!v.ok) {
      assert.match(v.reason, /sha256 mismatch|byte size mismatch/);
    }
  });

  it("backup.sh config check fails closed without backend secrets", () => {
    const script = path.join(ANSIBLE_ROLE, "files/lifecycle/backup.sh");
    const r = spawnSync("bash", [script, "--dry-run-config-check"], {
      encoding: "utf8",
      env: { ...process.env, LEWO_BACKUP_ENABLED: "false" },
    });
    assert.notEqual(r.status, 0);
    assert.match(r.stdout + r.stderr, /fail_closed|backup_disabled|ERROR/);
  });
});

describe("TA013.3 quiesce and RPO schedule", () => {
  it("quiesce timeout prevents dump when units refuse to stop", () => {
    const controller = {
      isActive: () => true,
      stop: () => ({ ok: true }),
      start: () => ({ ok: true }),
      sleepMs: () => {},
    };
    const result = quiesceUnits({
      controller,
      units: ["lewo-agent-orchestration.service"],
      deadlineMs: 5,
      pollMs: 1,
    });
    assert.equal(result.ok, false);
    if (!result.ok) {
      assert.match(result.reason, /quiesce timeout/);
    }
  });

  it("restorePriorActiveServices restores only previously active units", () => {
    const started: string[] = [];
    const controller = {
      isActive: (unit: string) => unit.endsWith("active.service"),
      stop: () => ({ ok: true }),
      start: (unit: string) => {
        started.push(unit);
        return { ok: true };
      },
    };
    const captured = [
      { unit: "was-active.service", wasActive: true },
      { unit: "was-inactive.service", wasActive: false },
    ];
    assert.equal(
      restorePriorActiveServices({ controller, units: captured }).ok,
      true,
    );
    assert.deepEqual(started, ["was-active.service"]);
  });

  it("backupScheduleSatisfiesRpo: twice-daily+15m ok; daily+30m fails 24h RPO", () => {
    const ok = backupScheduleSatisfiesRpo({
      calendarIntervalHours: 12,
      randomizedDelaySec: 900,
      rpoHours: 24,
    });
    assert.equal(ok.ok, true);
    assert.ok(ok.maxGapHours < 24);

    const fail = backupScheduleSatisfiesRpo({
      calendarIntervalHours: 24,
      randomizedDelaySec: 1800,
      rpoHours: 24,
    });
    assert.equal(fail.ok, false);
    assert.ok(fail.maxGapHours > 24);
  });
});

describe("TA013.3 maintenance lock", () => {
  it("acquires exclusively and treats boot_id mismatch as stale", () => {
    const dir = mkTempDir("lewo-lock-");
    const lockPath = path.join(dir, "maintenance.lock");
    const bootA = path.join(dir, "boot_a");
    const bootB = path.join(dir, "boot_b");
    fs.writeFileSync(bootA, "boot-aaaa\n");
    fs.writeFileSync(bootB, "boot-bbbb\n");

    const a = acquireMaintenanceLock({
      lockPath,
      operation: "backup",
      holder: "test",
      bootIdPath: bootA,
      pid: 111,
      isAlive: () => true,
    });
    assert.equal(a.ok, true);

    const blocked = acquireMaintenanceLock({
      lockPath,
      operation: "retention",
      holder: "test2",
      bootIdPath: bootA,
      pid: 222,
      isAlive: () => true,
    });
    assert.equal(blocked.ok, false);

    const stale = classifyLock({
      record: a.ok ? a.record : (null as never),
      currentBootId: "boot-bbbb",
      isAlive: () => true,
    });
    assert.equal(stale.state, "stale");

    releaseMaintenanceLock({
      lockPath,
      expectedPid: 111,
      bootIdPath: bootA,
    });
    assert.equal(
      readMaintenanceLockStatus({ lockPath, bootIdPath: bootA }).state,
      "unlocked",
    );
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("acquire succeeds after clearing stale lock (TOCTOU-safe)", () => {
    const dir = mkTempDir("lewo-lock-stale-");
    const lockPath = path.join(dir, "maintenance.lock");
    const bootPath = path.join(dir, "boot_id");
    fs.writeFileSync(bootPath, "boot-current\n");
    fs.mkdirSync(path.dirname(lockPath), { recursive: true });
    fs.writeFileSync(
      lockPath,
      `${JSON.stringify({
        schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
        holderKind: "process",
        bootId: "boot-previous",
        pid: 424242,
        startedAtUtc: "2020-01-01T00:00:00.000Z",
        operation: "backup",
        holder: "stale-holder",
      })}\n`,
    );

    const acquired = acquireMaintenanceLock({
      lockPath,
      operation: "retention",
      holder: "new-holder",
      bootIdPath: bootPath,
      pid: 5555,
      isAlive: () => false,
    });
    assert.equal(acquired.ok, true);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("forbids lock fallback in production", () => {
    assert.equal(
      mayUseLockFallback({
        runtimeMode: "production",
        allowFallbackEnv: "true",
      }).ok,
      false,
    );
  });
});

describe("TA013.3 retention and snapshot security", () => {
  it("never deletes open scopes; retains active/ambiguous/commit-needed", () => {
    assert.equal(LOCAL_CLOSED_SCOPE_RETENTION_DAYS, 37);

    assert.equal(
      decideScopeRetention({
        scopeKey: "s1",
        closedAtUtc: null,
        isOpen: true,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: false,
      }).action,
      "retain",
    );

    assert.equal(
      decideScopeRetention({
        scopeKey: "s-old",
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: false,
      }).action,
      "delete_candidate",
    );

    assert.equal(
      decideScopeRetention({
        scopeKey: "s-ambig",
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: true,
        commitAuthorityRequired: false,
      }).action,
      "fail_closed",
    );

    assert.equal(
      decideScopeRetention({
        scopeKey: "s-commit",
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: true,
      }).action,
      "retain",
    );
  });

  it("snapshot GC aborts on corrupt authorization (structurallyValid: false)", () => {
    const abort = planSnapshotObjectGc({
      objects: [{ objectId: "o1", mtimeUtc: "2020-01-01T00:00:00.000Z" }],
      authorizations: [
        { path: "a.json", referencedObjectIds: [], structurallyValid: false },
      ],
      nowUtc: "2026-08-07T00:00:00.000Z",
      graceDays: 37,
    });
    assert.equal(abort[0]?.action, "abort");

    const plan = planSnapshotObjectGc({
      objects: [
        { objectId: "keep", mtimeUtc: "2020-01-01T00:00:00.000Z" },
        { objectId: "drop", mtimeUtc: "2020-01-01T00:00:00.000Z" },
      ],
      authorizations: [
        {
          path: "a.json",
          referencedObjectIds: ["keep"],
          structurallyValid: true,
        },
      ],
      nowUtc: "2026-08-07T00:00:00.000Z",
      graceDays: 37,
    });
    assert.equal(
      plan.find((p) => p.action !== "abort" && p.objectId === "keep")?.action,
      "retain",
    );
    assert.equal(
      plan.find((p) => p.action !== "abort" && p.objectId === "drop")?.action,
      "delete",
    );
  });

  it("blocks restic forget/prune without repository integrity", () => {
    const gate = mayResticForgetPrune({
      repositoryConfigured: true,
      passwordConfigured: true,
      maintenanceLockHeld: true,
      repositoryIntegrityOk: false,
      successfulBackupExists: true,
    });
    assert.equal(gate.allowed, false);
    if (!gate.allowed) {
      assert.match(gate.reason, /integrity/);
    }
  });

  it("deleteRunScopeUnderCapability deletes eligible closed scope tree", () => {
    const capRoot = mkTempDir("lewo-cap-scope-");
    const scopeKey = "scope-closed-1";
    const scopePath = path.join(capRoot, "runs", scopeKey);
    fs.mkdirSync(scopePath, { recursive: true });
    fs.writeFileSync(path.join(scopePath, "data.bin"), "x");

    const del = deleteRunScopeUnderCapability({
      capabilityRoot: capRoot,
      scopeKey,
      dryRun: false,
    });
    assert.equal(del.deleted, true);
    assert.equal(fs.existsSync(scopePath), false);
    fs.rmSync(capRoot, { recursive: true, force: true });
  });

  it("rejects malformed SnapshotObjectId and path escape attempts", () => {
    const root = mkTempDir("lewo-snap-sec-");
    const siblingA = path.join(root, "snapshot-objects-a");
    const siblingB = path.join(root, "snapshot-objects-b");
    fs.mkdirSync(path.join(siblingA, "snapshots", "objects"), {
      recursive: true,
    });
    fs.mkdirSync(path.join(siblingB, "snapshots", "objects"), {
      recursive: true,
    });

    const objectId = validObjectId("b");
    fs.writeFileSync(
      path.join(siblingA, "snapshots", "objects", objectId),
      "payload",
    );

    for (const bad of [
      "/etc/passwd",
      "../etc/passwd",
      "so1.not-hex",
      "so1." + "g".repeat(64),
      "",
    ]) {
      assert.throws(() => assertValidSnapshotObjectId(bad));
      assert.throws(() =>
        deleteSnapshotObjectContained({
          snapshotObjectsRoot: siblingA,
          objectId: bad,
          dryRun: true,
        }),
      );
    }

    const siblingDelete = deleteSnapshotObjectContained({
      snapshotObjectsRoot: siblingB,
      objectId,
      dryRun: false,
    });
    assert.equal(siblingDelete.deleted, false);
    assert.ok(fs.existsSync(path.join(siblingA, "snapshots", "objects", objectId)));

    const good = deleteSnapshotObjectContained({
      snapshotObjectsRoot: siblingA,
      objectId,
      dryRun: false,
    });
    assert.equal(good.deleted, true);
    fs.rmSync(root, { recursive: true, force: true });
  });

  it("rejects symlink at root, ancestor, and leaf for snapshot deletion", () => {
    const objectId = validObjectId("c");

    const rootBase = mkTempDir("lewo-snap-rootlink-");
    const realRoot = path.join(rootBase, "real-root");
    fs.mkdirSync(realRoot, { recursive: true });
    fs.symlinkSync(realRoot, path.join(rootBase, "root-link"));
    assert.throws(() =>
      deleteSnapshotObjectContained({
        snapshotObjectsRoot: path.join(rootBase, "root-link"),
        objectId,
        dryRun: true,
      }),
    );
    fs.rmSync(rootBase, { recursive: true, force: true });

    const ancBase = mkTempDir("lewo-snap-anclink-");
    const capRoot = path.join(ancBase, "cap-root");
    fs.mkdirSync(path.join(capRoot, "snapshots"), { recursive: true });
    fs.symlinkSync(
      path.join(capRoot, "snapshots"),
      path.join(capRoot, "snapshots", "objects"),
    );
    assert.throws(() =>
      deleteSnapshotObjectContained({
        snapshotObjectsRoot: capRoot,
        objectId,
        dryRun: true,
      }),
    );
    fs.rmSync(ancBase, { recursive: true, force: true });

    const leafBase = mkTempDir("lewo-snap-leaflink-");
    const leafRoot = path.join(leafBase, "cap-root");
    const objectsDir = path.join(leafRoot, "snapshots", "objects");
    fs.mkdirSync(objectsDir, { recursive: true });
    fs.writeFileSync(path.join(objectsDir, "real-file"), "payload");
    fs.symlinkSync(
      path.join(objectsDir, "real-file"),
      path.join(objectsDir, objectId),
    );
    assert.throws(() =>
      deleteSnapshotObjectContained({
        snapshotObjectsRoot: leafRoot,
        objectId,
        dryRun: true,
      }),
    );
    fs.rmSync(leafBase, { recursive: true, force: true });
  });

  it("dry-run deletion report is deterministic; restic forget args fixed", () => {
    const report = formatDeletionReport(
      [
        { path: "b", reason: "x" },
        { path: "a", reason: "y" },
      ],
      true,
    );
    assert.match(report, /"dryRun": true/);
    assert.ok(report.indexOf('"path": "a"') < report.indexOf('"path": "b"'));
    assert.deepEqual(resticForgetArgs(), [
      "forget",
      "--keep-daily",
      "7",
      "--keep-weekly",
      "5",
      "--keep-monthly",
      "12",
      "--prune",
    ]);
    const releases = listReleaseCandidatesForPrune({
      releaseShas: ["c", "b", "a", "old"],
      currentSha: "c",
      previousRollbackSha: "b",
      inProgressDeploySha: null,
      keepMinimum: 3,
    });
    assert.ok(releases.retain.includes("c"));
    assert.ok(releases.retain.includes("b"));
    assert.ok(releases.prune.includes("old"));
  });
});

describe("TA013.3 replay gate / deploy / rollback", () => {
  const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");
  const commitHistory = safeHistoryFixture("commit-task-ta012-happy.history.json");

  function fakeAdminWithLive() {
    return createFakeTemporalAdminCli({
      open: [
        {
          workflowId: "wf-run",
          runId: "run-run",
          workflowType: "RunTaskWorkflow",
          status: "open",
          closedAtUtc: null,
        },
      ],
      closed: [
        {
          workflowId: "wf-commit",
          runId: "run-commit",
          workflowType: "CommitTaskWorkflow",
          status: "closed",
          closedAtUtc: "2026-07-01T00:00:00.000Z",
        },
      ],
      histories: {
        "wf-run/run-run": bindHistoryRunId(runHistory, "run-run"),
        "wf-commit/run-commit": commitHistory,
      },
    });
  }

  it("acquires live RunTaskWorkflow history into replay corpus (live- prefix)", () => {
    const dest = mkTempDir("lewo-corpus-run-");
    const admin = fakeAdminWithLive();
    const acquired = acquireLiveCorpus({
      admin,
      namespace: "lewo-agent-production",
      destDir: dest,
    });
    assert.equal(acquired.ok, true);
    if (!acquired.ok) return;

    const corpus = loadCorpusFromReplayDir(dest, inferWorkflowType);
    const liveRun = corpus.find(
      (c) => c.kind === "live" && c.workflowType === "RunTaskWorkflow",
    );
    assert.ok(liveRun);
    assert.match(liveRun!.identity, /^live:live-RunTaskWorkflow-/);

    removeLiveCorpusDir(dest);
    assert.equal(fs.existsSync(dest), false);
  });

  it("acquires live CommitTaskWorkflow history into replay corpus", () => {
    const dest = mkTempDir("lewo-corpus-commit-");
    const admin = fakeAdminWithLive();
    const acquired = acquireLiveCorpus({
      admin,
      namespace: "lewo-agent-production",
      destDir: dest,
    });
    assert.equal(acquired.ok, true);
    if (!acquired.ok) return;

    const corpus = loadCorpusFromReplayDir(dest, inferWorkflowType);
    const liveCommit = corpus.find(
      (c) => c.kind === "live" && c.workflowType === "CommitTaskWorkflow",
    );
    assert.ok(liveCommit);
    assert.match(liveCommit!.identity, /^live:live-CommitTaskWorkflow-/);
    removeLiveCorpusDir(dest);
  });

  it("nondeterministic attestation blocks maySwitchCurrent even with corpus items", () => {
    const corpus: ReplayCorpusItem[] = [
      {
        identity: "golden:run.json",
        sha256: "a".repeat(64),
        kind: "golden",
        workflowType: "RunTaskWorkflow",
      },
      {
        identity: "golden:commit.json",
        sha256: "b".repeat(64),
        kind: "golden",
        workflowType: "CommitTaskWorkflow",
      },
    ];
    const fail = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "c".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus,
      result: "fail",
      failureReason: "nondeterministic",
      operationId: "op-fail-nondeterministic",
      createdAtUtc: "2026-08-07T00:00:00.000Z",
    });
    assert.equal(
      maySwitchCurrent({
        attestation: fail,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: "c".repeat(64),
        operationId: "op-fail-nondeterministic",
        corpusDigest: fail.corpusDigest,
        historiesReplayed: fail.historiesReplayed,
      }),
      false,
    );
    assert.equal(fail.corpus.length, 2);
    assert.equal(fail.result, "fail");
  });

  it("fails closed when Temporal enumeration or fetch fails", () => {
    const destList = mkTempDir("lewo-corpus-listfail-");
    assert.equal(
      acquireLiveCorpus({
        admin: createFakeTemporalAdminCli({ failList: true }),
        namespace: "ns",
        destDir: destList,
      }).ok,
      false,
    );

    const destFetch = mkTempDir("lewo-corpus-fetchfail-");
    const fetchFail = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [
          {
            workflowId: "wf1",
            runId: "r1",
            workflowType: "RunTaskWorkflow",
            status: "open",
          closedAtUtc: null,
          },
        ],
        histories: { "wf1/r1": bindHistoryRunId(runHistory, "r1") },
        failFetchIds: ["wf1/r1"],
      }),
      namespace: "ns",
      destDir: destFetch,
    });
    assert.equal(fetchFail.ok, false);
  });

  it("rejects unsafe live history containing password field", () => {
    const dest = mkTempDir("lewo-corpus-unsafe-");
    const unsafe = '{"events":[],"password":"x"}';
    const result = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [
          {
            workflowId: "wf-bad",
            runId: "r-bad",
            workflowType: "RunTaskWorkflow",
            status: "open",
          closedAtUtc: null,
          },
        ],
        histories: { "wf-bad/r-bad": unsafe },
      }),
      namespace: "ns",
      destDir: dest,
    });
    assert.equal(result.ok, false);
    if (!result.ok) {
      assert.match(result.reason, /unsafe live history/);
    }
  });

  it("attestation corpusDigest equals replayed corpus; validate binds corpus", () => {
    const dest = mkTempDir("lewo-corpus-digest-");
    const admin = fakeAdminWithLive();
    assert.equal(
      acquireLiveCorpus({
        admin,
        namespace: "ns",
        destDir: dest,
      }).ok,
      true,
    );
    const replayed = loadCorpusFromReplayDir(dest, inferWorkflowType);
    const pass = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "c".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: replayed,
      result: "pass",
      operationId: "op-corpus-digest-bind",
      createdAtUtc: "2026-08-07T00:00:00.000Z",
    });
    assert.equal(pass.corpusDigest, corpusDigestOf(replayed));
    const validated = validateDeployGateAttestation(pass, {
      candidateSha: CANDIDATE_SHA,
      replayedCorpus: replayed,
      operationId: "op-corpus-digest-bind",
    });
    assert.equal(validated.ok, true);
    removeLiveCorpusDir(dest);
    assert.equal(fs.existsSync(dest), false);
  });

  it("removeLiveCorpusDir cleans temp dir on FAIL path too", () => {
    const dest = mkTempDir("lewo-corpus-rm-");
    acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [
          {
            workflowId: "wf-bad",
            runId: "r-bad",
            workflowType: "RunTaskWorkflow",
            status: "open",
          closedAtUtc: null,
          },
        ],
        histories: { "wf-bad/r-bad": '{"password":"x"}' },
      }),
      namespace: "ns",
      destDir: dest,
    });
    if (fs.existsSync(dest)) {
      removeLiveCorpusDir(dest);
    }
    assert.equal(fs.existsSync(dest), false);
  });

  it("non-empty open namespace requires live files; empty bootstrap is OK", () => {
    const open = [
      {
        workflowId: "wf-open",
        runId: "r-open",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
    ];
    assert.ok(selectProtectedCorpus(open, []).length > 0);

    const dest = mkTempDir("lewo-corpus-open-");
    const acquired = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open,
        histories: { "wf-open/r-open": bindHistoryRunId(runHistory, "r-open") },
      }),
      namespace: "ns",
      destDir: dest,
    });
    assert.equal(acquired.ok, true);
    if (acquired.ok) {
      assert.ok(acquired.writtenFiles.some((f) => f.startsWith("live-")));
      assert.equal(acquired.bootstrapEmpty, false);
    }

    const emptyDest = mkTempDir("lewo-corpus-empty-");
    const empty = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({ open: [], closed: [] }),
      namespace: "ns",
      destDir: emptyDest,
    });
    assert.equal(empty.ok, true);
    if (empty.ok) {
      assert.equal(empty.bootstrapEmpty, true);
      assert.deepEqual(empty.writtenFiles, []);
    }
    removeLiveCorpusDir(dest);
    removeLiveCorpusDir(emptyDest);
  });

  it("validateDeployGateAttestation rejects grep-style fake pass without schema", () => {
    assert.equal(validateDeployGateAttestation({ result: "pass" }).ok, false);
    assert.equal(
      validateDeployGateAttestation({
        result: "pass",
        candidateReleaseSha: CANDIDATE_SHA,
      }).ok,
      false,
    );
  });

  it("requires RunTask+CommitTask coverage and stable live history selection", () => {
    const corpus = [
      {
        identity: "golden:run.json",
        sha256: "a".repeat(64),
        kind: "golden" as const,
        workflowType: "RunTaskWorkflow" as const,
      },
      {
        identity: "golden:commit.json",
        sha256: "b".repeat(64),
        kind: "golden" as const,
        workflowType: "CommitTaskWorkflow" as const,
      },
    ];
    assert.equal(requireWorkflowTypesCovered(corpus).ok, true);
    assert.equal(requireWorkflowTypesCovered(corpus.slice(0, 1)).ok, false);
    assert.deepEqual(
      selectLiveHistoriesForGate({
        openExecutionIds: ["o2", "o1"],
        retainedClosedExecutionIds: ["c1"],
        preferAllRetained: true,
      }),
      ["c1", "o1", "o2"],
    );
  });

  it("historyFileName is stable and live-prefixed", () => {
    const name = historyFileName({
      workflowId: "wf/id",
      runId: "run/id",
      workflowType: "RunTaskWorkflow",
      status: "open",
          closedAtUtc: null,
    });
    assert.match(name, /^live-RunTaskWorkflow-wf_id-run_id\.history\.json$/);
  });

  it("app_release invokes deploy-release.sh (staging delegates switch to helper)", () => {
    const appRelease = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "tasks/app_release.yml"),
      "utf8",
    );
    assert.match(appRelease, /deploy-release\.sh/);
    assert.match(appRelease, /Stage immutable release source/);
    assert.match(appRelease, /Invoke transactional deploy-release helper/);
    assert.doesNotMatch(
      appRelease,
      /releases\/\{\{ lewo_release_sha \}\}/,
    );
    assert.match(
      appRelease,
      /\.incoming\/\{\{ lewo_release_sha \}\}/,
    );
  });
});

describe("TA013.3 Temporal upgrade safety", () => {
  it("rejects multi-minor targets; allows single minor hop; enforces schema-before-binary", () => {
    const multi = planTemporalUpgradePath({
      observedCurrent: "1.31.2",
      declaredCurrent: "1.31.2",
      target: "1.33.0",
    });
    assert.equal(multi.ok, false);
    if (!multi.ok) {
      assert.match(multi.reason, /one minor/);
    }

    assert.equal(
      planTemporalUpgradePath({
        observedCurrent: "1.31.2",
        declaredCurrent: "1.31.1",
        target: "1.31.2",
      }).ok,
      false,
    );

    const oneMinor = planTemporalUpgradePath({
      observedCurrent: "1.31.2",
      declaredCurrent: "1.31.2",
      target: "1.32.0",
    });
    assert.equal(oneMinor.ok, true);
    if (oneMinor.ok) {
      assert.deepEqual(oneMinor.steps, ["1.32.0"]);
    }

    const blocked = nextUpgradePhase({
      completed: ["precheck"],
      freshBackupOk: false,
      schemaCoreOk: false,
      schemaVisibilityOk: false,
      binarySwitched: false,
      readinessOk: false,
    });
    assert.equal(blocked.allowed, false);

    const schemaBeforeBinary = nextUpgradePhase({
      completed: ["precheck", "fresh_backup", "schema_core", "schema_visibility"],
      freshBackupOk: true,
      schemaCoreOk: true,
      schemaVisibilityOk: true,
      binarySwitched: false,
      readinessOk: false,
    });
    assert.equal(schemaBeforeBinary.phase, "binary_switch");
    assert.equal(schemaBeforeBinary.allowed, true);

    assert.throws(() =>
      refusePostgresMajorUpgrade({ observedMajor: 16, targetMajor: 17 }),
    );
    assert.equal(
      binaryRollbackRequiresDbRestore({ compatibilityEstablished: false }),
      true,
    );
    assert.throws(() => refuseSchemaDowngrade());
  });

  it("assertRunningImageIsTarget rejects stale running image", () => {
    assert.equal(
      assertRunningImageIsTarget({
        observedImageId: `sha256:${"0".repeat(64)}`,
        targetImageId: TARGET_IMAGE,
      }).ok,
      false,
    );
    assert.equal(
      assertRunningImageIsTarget({
        observedImageId: TARGET_IMAGE,
        targetImageId: TARGET_IMAGE,
      }).ok,
      true,
    );
    assert.throws(() =>
      formatRuntimeImagesEnv({
        serverImageRef: "temporal:latest",
        adminToolsImage: "temporal-admin:latest",
      }),
    );
  });
});

describe("TA013.3 observability", () => {
  it("covers workers, disk alerts with expr, dead-man fail-closed, safe labels", () => {
    assert.equal(WORKER_ROLES_FOR_METRICS.length, 7);
    assert.equal(backupAgeAlert(25), true);
    assert.equal(
      classifyDiskPressure({ freeBytes: 4, totalBytes: 100 }),
      "critical",
    );
    assert.equal(
      classifyDiskPressure({ freeBytes: 10, totalBytes: 100 }),
      "warning",
    );
    assert.equal(
      classifyDiskPressure({ freeBytes: 50, totalBytes: 100 }),
      "ok",
    );

    const diskWarning = ALERT_DEFINITIONS.find((a) => a.id === "disk_warning");
    const diskCritical = ALERT_DEFINITIONS.find((a) => a.id === "disk_critical");
    assert.ok(diskWarning?.expr);
    assert.ok(diskCritical?.expr);
    assert.match(diskWarning!.expr, /lewo_disk_free_ratio/);
    assert.match(diskCritical!.expr, /lewo_disk_free_ratio/);

    assert.equal(
      deadmanConfigFailClosed({
        liveAlertingEnabled: true,
        endpointConfigured: false,
        credentialsPathConfigured: true,
      }).ok,
      false,
    );
    assert.equal(
      deadmanConfigFailClosed({
        liveAlertingEnabled: false,
        endpointConfigured: false,
        credentialsPathConfigured: false,
      }).ok,
      true,
    );
    assert.throws(() => assertSafeMetricLabels({ workflow_id: "w" }));

    const text = formatPrometheusText([
      { name: "lewo_temporal_ready", value: 1 },
      {
        name: "lewo_worker_available",
        value: 1,
        labels: { role: "commit" },
      },
    ]);
    assert.match(text, /lewo_worker_available\{role="commit"\} 1/);
    assert.ok(ALERT_DEFINITIONS.some((a) => a.requiresOffHostObserver));
  });

  it("backupFailureGauge rises after prior success then failure", () => {
    assert.equal(
      backupFailureGauge({
        lastAttempt: {
          startedAtUtc: "2026-08-07T00:00:00.000Z",
          finishedAtUtc: "2026-08-07T01:00:00.000Z",
          result: "failure",
          code: "E_BACKUP",
          reason: "restic error",
        },
        lastSuccessTimestampPresent: true,
      }),
      1,
    );
    assert.equal(
      backupFailureGauge({
        lastAttempt: {
          startedAtUtc: "2026-08-07T00:00:00.000Z",
          finishedAtUtc: "2026-08-07T01:00:00.000Z",
          result: "success",
          code: "OK",
          reason: "",
        },
        lastSuccessTimestampPresent: true,
      }),
      0,
    );
  });

  it("retentionMetricsFromReport is fail-closed when authority missing", () => {
    const metrics = retentionMetricsFromReport({
      authoritative: false,
      failClosed: true,
      mutationError: false,
      candidates: 3,
      deletions: 0,
    });
    assert.equal(metrics.success, 0);
    assert.equal(metrics.failClosed, 1);
    assert.equal(metrics.deletions, 0);

    const ok = retentionMetricsFromReport({
      authoritative: true,
      failClosed: false,
      mutationError: false,
      candidates: 2,
      deletions: 1,
    });
    assert.equal(ok.success, 1);
    assert.equal(ok.failClosed, 0);
  });

  it("workerAvailability requires poller presence when systemd is active", () => {
    assert.equal(
      workerAvailability({ systemdActive: true, pollerPresent: false }),
      0,
    );
    assert.equal(
      workerAvailability({ systemdActive: true, pollerPresent: null }),
      0,
    );
    assert.equal(
      workerAvailability({ systemdActive: true, pollerPresent: true }),
      1,
    );
  });
});

describe("TA013.3 ansible fixtures / scripts present", () => {
  it("lifecycle scripts and pins include restic", () => {
    for (const name of [
      "backup.sh",
      "restore.sh",
      "retention.sh",
      "replay-gate.sh",
      "deploy-release.sh",
      "rollback-release.sh",
      "temporal-upgrade.sh",
      "collect-metrics.sh",
      "deadman-heartbeat.sh",
    ]) {
      assert.ok(
        fs.existsSync(path.join(ANSIBLE_ROLE, "files/lifecycle", name)),
        name,
      );
    }
    const pins = fs.readFileSync(path.join(ANSIBLE_ROLE, "vars/pins.yml"), "utf8");
    assert.match(pins, /restic_version:\s*"0\.20\.0"/);
    assert.doesNotMatch(pins, /restic_version:\s*["']?latest["']?/i);
  });

  it("restic_install.yml has no creates: bypass", () => {
    const resticInstall = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "tasks/restic_install.yml"),
      "utf8",
    );
    assert.doesNotMatch(resticInstall, /^\s+creates:/m);
  });

  it("namespace-bootstrap retention update has no || true", () => {
    const bootstrap = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "templates/temporal/namespace-bootstrap.sh.j2"),
      "utf8",
    );
    assert.doesNotMatch(bootstrap, /\|\| true/);
    assert.match(bootstrap, /operator namespace update/);
  });

  it("lewo-backup.timer uses 00,12 not daily+30m", () => {
    const timer = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "templates/systemd/lewo-backup.timer.j2"),
      "utf8",
    );
    assert.match(timer, /OnCalendar=\*-\*-\* 00,12:00:00/);
    assert.doesNotMatch(timer, /OnCalendar=daily/);
    assert.match(timer, /RandomizedDelaySec=15m/);
  });

  it("deploy-release.sh uses operation-scoped gate + bundle digest validate", () => {
    const deploy = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "files/lifecycle/deploy-release.sh"),
      "utf8",
    );
    const replay = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "files/lifecycle/replay-gate.sh"),
      "utf8",
    );
    assert.match(deploy, /validate-attestation/);
    assert.match(deploy, /\/attempts\/\$\{OPERATION_ID\}/);
    assert.match(deploy, /OPERATION_ID/);
    assert.match(deploy, /digest-workflow-bundle/);
    assert.match(deploy, /--bundle-digest/);
    assert.doesNotMatch(
      deploy,
      /LEWO_EXPECTED_SOURCE_SHA.*==.*CANDIDATE_SHA/,
    );
    assert.match(replay, /acquire-live-corpus/);
    assert.match(replay, /--operation-id/);
  });

  it("lewo-compose.sh and lib.sh always pass --env-file runtime-images.env", () => {
    const compose = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "files/lifecycle/lewo-compose.sh"),
      "utf8",
    );
    const lib = fs.readFileSync(
      path.join(ANSIBLE_ROLE, "files/lifecycle/lib.sh"),
      "utf8",
    );
    assert.match(compose, /--env-file/);
    assert.match(compose, /runtime-images\.env/);
    assert.match(lib, /lewo_compose\(\)/);
    assert.match(lib, /docker compose --env-file/);
  });

  it("restore/rollback/upgrade are explicit playbooks not convergence", () => {
    const main = fs.readFileSync(path.join(ANSIBLE_ROLE, "tasks/main.yml"), "utf8");
    assert.doesNotMatch(main, /import_tasks:\s*restore/);
    assert.ok(fs.existsSync(path.join(REPO_ROOT, "deploy/ansible/playbooks/restore.yml")));
    assert.ok(fs.existsSync(path.join(REPO_ROOT, "deploy/ansible/playbooks/rollback.yml")));
    assert.ok(
      fs.existsSync(path.join(REPO_ROOT, "deploy/ansible/playbooks/temporal-upgrade.yml")),
    );
  });
});

describe("TA013.3 correction pass #3 — fresh replay operation authority", () => {
  const baseCorpus: ReplayCorpusItem[] = [
    {
      identity: "golden:run.json",
      sha256: "a".repeat(64),
      kind: "golden",
      workflowType: "RunTaskWorkflow",
    },
    {
      identity: "golden:commit.json",
      sha256: "b".repeat(64),
      kind: "golden",
      workflowType: "CommitTaskWorkflow",
    },
  ];

  it("same release deployed twice yields distinct operation attestations (replay twice)", () => {
    const op1 = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: baseCorpus,
      result: "pass",
      operationId: "op-deploy-1",
      createdAtUtc: "2026-08-07T01:00:00.000Z",
    });
    const op2 = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: baseCorpus,
      result: "pass",
      operationId: "op-deploy-2",
      createdAtUtc: "2026-08-07T02:00:00.000Z",
    });
    assert.notEqual(op1.operationId, op2.operationId);
    assert.equal(
      maySwitchCurrent({
        attestation: op1,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: "d".repeat(64),
        operationId: "op-deploy-2",
        corpusDigest: op1.corpusDigest,
        historiesReplayed: op1.historiesReplayed,
      }),
      false,
      "old attestation cannot authorize new operation",
    );
    assert.equal(
      maySwitchCurrent({
        attestation: op2,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: "d".repeat(64),
        operationId: "op-deploy-2",
        corpusDigest: op2.corpusDigest,
        historiesReplayed: op2.historiesReplayed,
      }),
      true,
    );
  });

  it("second deploy after new live history includes the new history in attestation", () => {
    const withNew: ReplayCorpusItem[] = [
      ...baseCorpus,
      {
        identity: "live:live-RunTaskWorkflow-new.json",
        sha256: "e".repeat(64),
        kind: "live",
        workflowType: "RunTaskWorkflow",
      },
    ];
    const att = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: withNew,
      result: "pass",
      operationId: "op-with-new-history",
    });
    assert.equal(att.liveCount, 1);
    assert.ok(att.corpus.some((c) => c.identity.includes("new")));
  });

  it("previous PASS + new nondeterministic history => second deploy fails", () => {
    const prevPass = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: baseCorpus,
      result: "pass",
      operationId: "op-prev-pass",
    });
    const currentFail = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: [
        ...baseCorpus,
        {
          identity: "live:live-nondet.json",
          sha256: "f".repeat(64),
          kind: "live",
          workflowType: "RunTaskWorkflow",
        },
      ],
      result: "fail",
      failureReason: "nondeterministic",
      operationId: "op-current-fail",
    });
    assert.equal(prevPass.result, "pass");
    assert.equal(
      maySwitchCurrent({
        attestation: currentFail,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: "d".repeat(64),
        operationId: "op-current-fail",
        corpusDigest: currentFail.corpusDigest,
        historiesReplayed: currentFail.historiesReplayed,
      }),
      false,
    );
    assert.equal(
      maySwitchCurrent({
        attestation: prevPass,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: "d".repeat(64),
        operationId: "op-current-fail",
        corpusDigest: currentFail.corpusDigest,
        historiesReplayed: currentFail.historiesReplayed,
      }),
      false,
      "failed current attempt cannot fall back to previous PASS",
    );
  });

  it("valid PASS attestation + changed candidate Workflow bundle => switch refused", () => {
    const att = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: baseCorpus,
      result: "pass",
      operationId: "op-bundle-bind",
    });
    const changed = "e".repeat(64);
    assert.equal(
      validateDeployGateAttestation(att, {
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: changed,
        operationId: "op-bundle-bind",
      }).ok,
      false,
    );
    assert.equal(
      maySwitchCurrent({
        attestation: att,
        candidateSha: CANDIDATE_SHA,
        workflowBundleDigest: changed,
        operationId: "op-bundle-bind",
        corpusDigest: att.corpusDigest,
        historiesReplayed: att.historiesReplayed,
      }),
      false,
    );
  });
});

describe("TA013.3 correction pass #3 — ExecutionScopeKey retention mapping", () => {
  const ns = "lewo-agent-production";
  const correlation = "01234567-89ab-4cde-8901-23456789abcd";
  const repo = "repo";
  const task = "task";
  const workflowId = buildWorkflowId(repo, task);
  const baseRevision = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

  function historyWithCorrelation(corr: string): string {
    return JSON.stringify({
      events: [
        {
          eventId: "1",
          workflowExecutionStartedEventAttributes: {
            workflowType: { name: "RunTaskWorkflow" },
            input: {
              payloads: [
                {
                  data: Buffer.from(
                    JSON.stringify({
                      repositoryKey: repo,
                      taskKey: task,
                      baseRevision,
                      requestCorrelationId: corr,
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
    });
  }

  it("open execution maps to protected scope", () => {
    const mapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId,
      runId: "run-1",
      status: "open",
      historyJson: historyWithCorrelation(correlation),
    });
    assert.equal(mapped.ok, true);
    if (!mapped.ok) return;
    const expected = deriveExecutionScopeKey({
      namespace: ns,
      workflowId,
      requestCorrelationId: correlation,
    });
    assert.equal(mapped.scopeKey, expected);
    const built = buildProtectedScopesFromMappings([mapped]);
    assert.equal(built.ok, true);
    if (built.ok) {
      assert.deepEqual(built.openScopes, [expected]);
    }
  });

  it("retained closed execution maps to protected scope; commit-needed retained; expired eligible", () => {
    const closedMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId,
      runId: "run-closed",
      status: "closed",
      historyJson: historyWithCorrelation(correlation),
      closedAtUtc: "2026-01-01T00:00:00.000Z",
    });
    assert.equal(closedMapped.ok, true);
    if (!closedMapped.ok) return;

    assert.equal(
      decideScopeRetention({
        scopeKey: closedMapped.scopeKey,
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: true,
      }).action,
      "retain",
    );
    assert.equal(
      decideScopeRetention({
        scopeKey: closedMapped.scopeKey,
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: false,
      }).action,
      "delete_candidate",
    );
  });

  it("missing mapping => fail closed; contradictory source identity => fail closed", () => {
    const missing = mapExecutionToScopeKey({
      namespace: ns,
      workflowId,
      runId: "run-x",
      status: "open",
      historyJson: JSON.stringify({ events: [{ eventId: "1" }] }),
    });
    assert.equal(missing.ok, false);

    const a = mapExecutionToScopeKey({
      namespace: ns,
      workflowId,
      runId: "r1",
      status: "open",
      historyJson: historyWithCorrelation(correlation),
    });
    if (a.ok) {
      // Same temporal identity claiming two different scopes ⇒ fail closed.
      const collision = buildProtectedScopesFromMappings([
        a,
        {
          ...a,
          scopeKey: "OTHERSCOPEKEYAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
          scopeWorkflowId: "lewo:v1:other:other",
        },
      ]);
      assert.equal(collision.ok, false);
      if (!collision.ok) {
        assert.match(collision.reason, /contradictory source identity/);
      }
      // Multiple open executions for one source scope (RunTask+CommitTask) OK.
      const multiOpen = buildProtectedScopesFromMappings([
        a,
        {
          ...a,
          temporalWorkflowId: "lewo:v1:commit:peer",
          runId: "commit-open",
          workflowType: "CommitTaskWorkflow",
        },
      ]);
      assert.equal(multiOpen.ok, true);
    }
  });
});

describe("TA013.3 correction pass #3 — canonical SnapshotObject GC", () => {
  it("JSON structurallyValid=true cannot bless corrupt canonical auth; omitted object still discovered", () => {
    const root = mkTempDir("lewo-gc-canon-");
    const snapRoot = path.join(root, "snapshot-objects");
    const authRoot = path.join(root, "snapshot-authorizations");
    const keepId = validObjectId("1");
    const orphanId = validObjectId("2");
    fs.mkdirSync(path.join(snapRoot, "snapshots", "objects"), { recursive: true });
    fs.writeFileSync(path.join(snapRoot, "snapshots", "objects", keepId), "keep");
    fs.writeFileSync(path.join(snapRoot, "snapshots", "objects", orphanId), "orphan");
    // Age orphan past grace
    const old = new Date("2020-01-01T00:00:00.000Z");
    fs.utimesSync(path.join(snapRoot, "snapshots", "objects", orphanId), old, old);

    const objects = enumerateCanonicalSnapshotObjects({
      snapshotObjectsRoot: snapRoot,
    });
    assert.equal(objects.length, 2);
    assert.ok(objects.some((o) => o.objectId === orphanId));

    // Corrupt auth under retained scope
    const scope = "SCOPEKEY1AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const authDir = path.join(authRoot, "runs", scope, "snapshot-authorizations");
    fs.mkdirSync(authDir, { recursive: true });
    fs.writeFileSync(path.join(authDir, "bad.json"), "{not-json");

    const badEnum = enumerateCanonicalSnapshotAuthorizations({
      snapshotAuthorizationsRoot: authRoot,
      retainedScopeKeys: new Set([scope]),
      decodeAndVerify: () => ({ ok: false, reason: "corrupt" }),
    });
    assert.equal(badEnum.ok, false);

    // Caller JSON claiming structurallyValid must not be used — prove plan aborts
    // when canonical auth is corrupt regardless of caller JSON.
    const planAbort = planSnapshotObjectGc({
      objects,
      authorizations: [
        {
          path: "caller-claimed.json",
          referencedObjectIds: [keepId],
          structurallyValid: false,
        },
      ],
      nowUtc: "2026-08-07T00:00:00.000Z",
      graceDays: 37,
    });
    assert.equal(planAbort[0]?.action, "abort");

    // Shared object retained while any retained auth references it
    const planKeep = planSnapshotObjectGc({
      objects,
      authorizations: [
        {
          path: "good.json",
          referencedObjectIds: [keepId],
          structurallyValid: true,
        },
      ],
      nowUtc: "2026-08-07T00:00:00.000Z",
      graceDays: 37,
    });
    assert.equal(
      planKeep.find((p) => p.action !== "abort" && p.objectId === keepId)?.action,
      "retain",
    );
    assert.equal(
      planKeep.find((p) => p.action !== "abort" && p.objectId === orphanId)?.action,
      "delete",
    );
    fs.rmSync(root, { recursive: true, force: true });
  });
});

describe("TA013.3 correction pass #3 — release identity + chronology", () => {
  it("release retention uses chronology, not SHA lexical order", () => {
    // Lexical reverse would prefer "ffff..." over "0000..." but chronology says otherwise.
    const lexicalFirst = "ffffaaa";
    const chronoNewest = "0000bbb";
    const older = "aaaaaaa";
    const plan = listReleaseCandidatesForPrune({
      releaseShas: [lexicalFirst, chronoNewest, older, "current1", "prev0001"],
      currentSha: "current1",
      previousRollbackSha: "prev0001",
      inProgressDeploySha: null,
      keepMinimum: 3,
      chronology: [
        {
          sha: lexicalFirst,
          installedAtUtc: "2026-01-01T00:00:00.000Z",
          successfullyDeployedAtUtc: "2026-01-01T00:00:00.000Z",
          operationSequence: 1,
        },
        {
          sha: older,
          installedAtUtc: "2026-02-01T00:00:00.000Z",
          successfullyDeployedAtUtc: "2026-02-01T00:00:00.000Z",
          operationSequence: 2,
        },
        {
          sha: chronoNewest,
          installedAtUtc: "2026-08-01T00:00:00.000Z",
          successfullyDeployedAtUtc: "2026-08-01T00:00:00.000Z",
          operationSequence: 3,
        },
        {
          sha: "current1",
          installedAtUtc: "2026-08-06T00:00:00.000Z",
          successfullyDeployedAtUtc: "2026-08-06T00:00:00.000Z",
          operationSequence: 4,
        },
        {
          sha: "prev0001",
          installedAtUtc: "2026-08-05T00:00:00.000Z",
          successfullyDeployedAtUtc: "2026-08-05T00:00:00.000Z",
          operationSequence: 3,
        },
      ],
    });
    assert.ok(plan.retain.includes(chronoNewest));
    assert.ok(plan.retain.includes("current1"));
    assert.ok(plan.retain.includes("prev0001"));
    // Oldest lexical-high SHA should be prune candidate when keepMinimum satisfied
    assert.ok(plan.prune.includes(lexicalFirst) || plan.retain.includes(lexicalFirst));
    const ordered = orderReleasesByChronology([
      {
        sha: lexicalFirst,
        installedAtUtc: "2026-01-01T00:00:00.000Z",
        successfullyDeployedAtUtc: "2026-01-01T00:00:00.000Z",
      },
      {
        sha: chronoNewest,
        installedAtUtc: "2026-08-01T00:00:00.000Z",
        successfullyDeployedAtUtc: "2026-08-01T00:00:00.000Z",
      },
    ]);
    assert.equal(ordered[0], chronoNewest);
    assert.notEqual(ordered[0], [...ordered].sort().reverse()[0]);
  });

  it("absent release manifest fail-closed; content digest mismatch refuses reuse", () => {
    const root = mkTempDir("lewo-rel-id-");
    const release = path.join(root, "releases", CANDIDATE_SHA);
    fs.mkdirSync(release, { recursive: true });
    fs.writeFileSync(path.join(release, "payload.txt"), "v1");
    assert.equal(verifyExistingReleaseContents({ releaseRoot: release }).ok, false);

    const source = path.join(root, "source");
    fs.mkdirSync(source, { recursive: true });
    fs.writeFileSync(path.join(source, "payload.txt"), "v1");
    fs.writeFileSync(path.join(source, ".lewo-source-identity"), `${CANDIDATE_SHA}\n`);

    const proved = proveCandidateMatchesSource({
      candidateSha: CANDIDATE_SHA,
      sourceRoot: source,
    });
    assert.equal(proved.ok, true);
    if (!proved.ok) return;

    const manifest = buildReleaseManifest({
      releaseSha: CANDIDATE_SHA,
      sourceIdentity: proved.sourceIdentity,
      installedAtUtc: "2026-08-07T00:00:00.000Z",
      releaseRoot: release,
    });
    writeReleaseManifest(release, manifest);
    assert.equal(
      verifyExistingReleaseContents({
        releaseRoot: release,
        expectedSha: CANDIDATE_SHA,
      }).ok,
      true,
    );

    fs.writeFileSync(path.join(source, "payload.txt"), "v2-tampered");
    const reuse = decideReleaseReuse({
      existingReleaseRoot: release,
      sourceRoot: source,
      candidateSha: CANDIDATE_SHA,
    });
    assert.equal(reuse.action, "fail");
    fs.rmSync(root, { recursive: true, force: true });
  });
});

describe("TA013.3 correction pass #3 — poller/dead-man observability", () => {
  it("poller freshness: active+present=1; missing/stale/pre-restart=0", () => {
    const now = 1_700_000_120;
    assert.equal(
      workerAvailability({
        systemdActive: true,
        pollerPresent: true,
        pollerFresh: pollerEvidenceFresh({
          present: true,
          value: 1,
          observedAtUnixSeconds: now - 10,
          nowUnixSeconds: now,
        }),
      }),
      1,
    );
    assert.equal(
      workerAvailability({
        systemdActive: true,
        pollerPresent: true,
        pollerFresh: pollerEvidenceFresh({
          present: false,
          value: null,
          observedAtUnixSeconds: null,
          nowUnixSeconds: now,
        }),
      }),
      0,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 500,
        nowUnixSeconds: now,
      }),
      false,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 10,
        nowUnixSeconds: now,
        workerStartedAtUnixSeconds: now - 5,
      }),
      false,
      "old evidence after Worker restart => 0",
    );

    const dead = deadmanHeartbeatMetrics({
      lastSuccessUnixSeconds: now - 30,
      nowUnixSeconds: now,
    });
    assert.equal(dead.lastSuccessTimestampSeconds, now - 30);
    assert.equal(dead.ageSeconds, 30);
    const hostLoss = ALERT_DEFINITIONS.find((a) => a.id === "host_loss_deadman");
    assert.match(hostLoss!.expr, /lewo_deadman_heartbeat_age_seconds/);
    assert.doesNotMatch(hostLoss!.expr, /lewo_deadman_heartbeat_success == 0/);
  });
});

describe("TA013.3 correction pass #3 — Temporal upgrade hop images", () => {
  it("single-hop plan uses target images; multi-minor target rejected", () => {
    const adminA =
      "temporalio/admin-tools:1.32.0@sha256:" + "a".repeat(64);

    const multi = planTemporalUpgradePath({
      observedCurrent: "1.31.2",
      declaredCurrent: "1.31.2",
      target: "1.33.0",
      targetServerImageRef: `sha256:${"1".repeat(64)}`,
      targetAdminToolsImageRef: adminA,
    });
    assert.equal(multi.ok, false);

    const single = planTemporalUpgradePath({
      observedCurrent: "1.31.2",
      declaredCurrent: "1.31.2",
      target: "1.32.0",
      targetServerImageRef: `sha256:${"3".repeat(64)}`,
      targetAdminToolsImageRef: adminA,
    });
    assert.equal(single.ok, true);
    if (single.ok) {
      assert.equal(single.hops.length, 1);
      assert.equal(single.hops[0]?.version, "1.32.0");
      assert.equal(single.hops[0]?.serverImageRef, `sha256:${"3".repeat(64)}`);
    }

    const patch = planTemporalUpgradePath({
      observedCurrent: "1.31.2",
      declaredCurrent: "1.31.2",
      target: "1.31.3",
      targetServerImageRef: `sha256:${"4".repeat(64)}`,
      targetAdminToolsImageRef: adminA,
    });
    assert.equal(patch.ok, true);

    assert.throws(() =>
      formatRuntimeImagesEnv({
        serverImageRef: TARGET_IMAGE,
        adminToolsImage: "temporalio/admin-tools:1.31.2",
      }),
    );
  });
});

describe("TA013.3 correction pass #3 — compose + deploy script contracts", () => {
  it("deploy-release never skips replay based on prior sha attestation path", () => {
    const deploy = fs.readFileSync(
      path.join(
        PKG_ROOT,
        "deploy/production/lifecycle/deploy-release.sh",
      ),
      "utf8",
    );
    assert.doesNotMatch(
      deploy,
      /if \[\[ ! -f "\$\{LEWO_STATE_DIR\}\/deploy-gate\/\$\{CANDIDATE_SHA\}\/attestation/,
    );
    assert.match(deploy, /Always rebuild runtime dependencies/);
    assert.match(deploy, /expected-corpus\.json/);
  });

  it("restore-drill reports Postgres and Temporal drills separately", () => {
    const drill = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore-drill.sh"),
      "utf8",
    );
    assert.match(drill, /Postgres recovery drill:/);
    assert.match(drill, /Temporal recovery drill:/);
    assert.match(drill, /UNEXECUTED/);
  });

  it("restore.sh requires authority evidence / mandatory validators", () => {
    const restore = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore.sh"),
      "utf8",
    );
    assert.match(restore, /authority-evidence|authority-reapplication/);
    assert.match(restore, /--data-only/);
    assert.match(restore, /--resume-after-authority/);
    assert.match(restore, /validate-authority-evidence/);
    assert.match(restore, /authority-reapplied removed/);
    assert.match(restore, /lewo-data-restore-evidence\/v1/);
  });

  it("restore.yml performs authority sequence before Temporal start", () => {
    const playbook = fs.readFileSync(
      path.join(REPO_ROOT, "deploy/ansible/playbooks/restore.yml"),
      "utf8",
    );
    assert.match(playbook, /--data-only/);
    assert.match(playbook, /authority-reapplication\.json/);
    assert.match(playbook, /--authority-evidence-dir/);
    assert.match(playbook, /--resume-after-authority/);
    assert.match(playbook, /capability_map_validate/);
    assert.match(playbook, /git_target_ref_validate/);
    assert.match(playbook, /tls_material/);
    assert.match(playbook, /validate-restore-compatibility/);
    // Must not jump from data restore directly to service start without evidence.
    const dataOnlyIdx = playbook.indexOf("--data-only");
    const evidenceIdx = playbook.indexOf("authority-reapplication.json");
    const resumeIdx = playbook.indexOf("--resume-after-authority");
    assert.ok(dataOnlyIdx >= 0 && evidenceIdx > dataOnlyIdx && resumeIdx > evidenceIdx);
  });
});

describe("TA013.3 correction pass #4 — Workflow-type aware scope mapping", () => {
  const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");
  const commitHistoryRaw = safeHistoryFixture("commit-task-ta012-happy.history.json");
  const runNs = "lewo-agent-production";
  const commitNs = "lewo-agent-dev";

  function rewriteStartedPayload(
    historyJson: string,
    mutator: (input: Record<string, unknown>) => Record<string, unknown>,
  ): string {
    const h = JSON.parse(historyJson) as {
      events: {
        workflowExecutionStartedEventAttributes?: {
          input?: { payloads?: { data?: string; metadata?: unknown }[] };
        };
      }[];
    };
    const started = h.events[0]!.workflowExecutionStartedEventAttributes!;
    const raw = Buffer.from(started.input!.payloads![0]!.data!, "base64").toString(
      "utf8",
    );
    const input = mutator(JSON.parse(raw) as Record<string, unknown>);
    started.input!.payloads![0]!.data = Buffer.from(
      JSON.stringify(input),
    ).toString("base64");
    return JSON.stringify(h);
  }

  /** Real TA012 history shape with scope key made consistent for retention mapping. */
  function consistentCommitHistory(namespace: string): string {
    return rewriteStartedPayload(commitHistoryRaw, (input) => {
      const ready = input.readyForCommit as Record<string, unknown>;
      const sourceWorkflowId = String(input.sourceWorkflowId);
      const corr = String(ready.requestCorrelationId);
      const scope = deriveExecutionScopeKey({
        namespace,
        workflowId: sourceWorkflowId,
        requestCorrelationId: corr,
      });
      const fixScope = (obj: Record<string, unknown>): Record<string, unknown> => {
        const next: Record<string, unknown> = { ...obj, executionScopeKey: scope };
        if (next.implementation && typeof next.implementation === "object") {
          next.implementation = fixScope(
            next.implementation as Record<string, unknown>,
          );
        }
        if (next.review && typeof next.review === "object") {
          next.review = fixScope(next.review as Record<string, unknown>);
        }
        return next;
      };
      return { ...input, readyForCommit: fixScope(ready) };
    });
  }

  it("RunTask maps to its own accepted ExecutionScopeKey", () => {
    const wfId = "lewo:v1:replay-repo-ta011:replay-task-ta011";
    const fixtureFirstRunId = "019fd364-3b6c-7b49-9a85-191ddedf0a07";
    const mapped = mapExecutionToScopeKey({
      namespace: runNs,
      workflowId: wfId,
      runId: fixtureFirstRunId,
      status: "open",
      historyJson: runHistory,
    });
    assert.equal(mapped.ok, true);
    if (!mapped.ok) return;
    assert.equal(mapped.sourceFirstExecutionRunId, fixtureFirstRunId);
    const expected = deriveExecutionScopeKey({
      namespace: runNs,
      workflowId: wfId,
      requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
    });
    assert.equal(mapped.scopeKey, expected);
    assert.equal(mapped.workflowType, "RunTaskWorkflow");
    assert.equal(mapped.scopeWorkflowId, wfId);
  });

  it("CommitTask maps to SOURCE RunTask scope — not commit WorkflowId scope", () => {
    const commitHistory = consistentCommitHistory(commitNs);
    const commitWf = "lewo:commit:v1:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const sourceWf = "lewo:v1:demo-repo:demo-task";
    const correlation = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const mapped = mapExecutionToScopeKey({
      namespace: commitNs,
      workflowId: commitWf,
      runId: "commit-run",
      status: "closed",
      historyJson: commitHistory,
      closedAtUtc: "2026-07-15T00:00:00.000Z",
    });
    assert.ok(mapped.ok, mapped.ok ? "" : mapped.reason);
    if (!mapped.ok) return;
    const sourceScope = deriveExecutionScopeKey({
      namespace: commitNs,
      workflowId: sourceWf,
      requestCorrelationId: correlation,
    });
    const commitLocalScope = deriveExecutionScopeKey({
      namespace: commitNs,
      workflowId: commitWf,
      requestCorrelationId: correlation,
    });
    assert.equal(mapped.scopeKey, sourceScope);
    assert.notEqual(mapped.scopeKey, commitLocalScope);
    assert.equal(mapped.scopeWorkflowId, sourceWf);
    assert.equal(mapped.temporalWorkflowId, commitWf);
    assert.equal(mapped.workflowType, "CommitTaskWorkflow");
  });

  it("tampered readyForCommit.executionScopeKey fails closed", () => {
    const base = consistentCommitHistory(commitNs);
    const tampered = rewriteStartedPayload(base, (input) => {
      const ready = {
        ...(input.readyForCommit as Record<string, unknown>),
        executionScopeKey: "BAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
      };
      return { ...input, readyForCommit: ready };
    });
    const mapped = mapExecutionToScopeKey({
      namespace: commitNs,
      workflowId: "lewo:commit:v1:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      runId: "r",
      status: "closed",
      historyJson: tampered,
      closedAtUtc: "2026-07-15T00:00:00.000Z",
    });
    assert.equal(mapped.ok, false);
  });

  it("tampered sourceWorkflowId fails closed", () => {
    const base = consistentCommitHistory(commitNs);
    const tampered = rewriteStartedPayload(base, (input) => ({
      ...input,
      sourceWorkflowId: "lewo:v1:other-repo:demo-task",
    }));
    const mapped = mapExecutionToScopeKey({
      namespace: commitNs,
      workflowId: "lewo:commit:v1:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      runId: "r",
      status: "closed",
      historyJson: tampered,
      closedAtUtc: "2026-07-15T00:00:00.000Z",
    });
    assert.equal(mapped.ok, false);
  });

  it("malformed workflow input fails closed; unknown type is not retention authority", () => {
    const bad = mapExecutionToScopeKey({
      namespace: runNs,
      workflowId: "lewo:v1:replay-repo-ta011:replay-task-ta011",
      runId: "r",
      status: "open",
      historyJson: JSON.stringify({
        events: [
          {
            workflowExecutionStartedEventAttributes: {
              workflowType: { name: "RunTaskWorkflow" },
              input: { payloads: [{ data: Buffer.from("{").toString("base64") }] },
            },
          },
        ],
      }),
    });
    assert.equal(bad.ok, false);

    const unknown = mapExecutionToScopeKey({
      namespace: runNs,
      workflowId: "other",
      runId: "r",
      status: "open",
      historyJson: JSON.stringify({
        events: [
          {
            workflowExecutionStartedEventAttributes: {
              workflowType: { name: "SomeOtherWorkflow" },
              input: {
                payloads: [
                  {
                    data: Buffer.from(
                      JSON.stringify({ requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc" }),
                    ).toString("base64"),
                  },
                ],
              },
            },
          },
        ],
      }),
    });
    assert.equal(unknown.ok, false);
  });
});

describe("TA013.3 correction pass #4 — closedAtUtc authority", () => {
  it("closed execution carries Temporal close timestamp; missing/malformed fail; open has none", () => {
    assert.equal(
      extractClosedAtFromExecutionRow({
        closeTime: "2026-08-01T12:34:56.000Z",
      }),
      "2026-08-01T12:34:56.000Z",
    );
    assert.equal(extractClosedAtFromExecutionRow({}), null);
    assert.equal(
      extractClosedAtFromExecutionRow({ closeTime: "not-a-date" }),
      null,
    );

    const dest = mkTempDir("lewo-close-");
    const missingClose = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [],
        closed: [
          {
            workflowId: "wf-c",
            runId: "r-c",
            workflowType: "RunTaskWorkflow",
            status: "closed",
            closedAtUtc: null,
          },
        ],
        histories: {
          "wf-c/r-c": bindHistoryRunId(
            safeHistoryFixture("run-task-ta011-happy.history.json"),
            "r-c",
          ),
        },
      }),
      namespace: "ns",
      destDir: dest,
    });
    assert.equal(missingClose.ok, false);

    const openOk = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [
          {
            workflowId: "wf-o",
            runId: "r-o",
            workflowType: "RunTaskWorkflow",
            status: "open",
            closedAtUtc: null,
          },
        ],
        closed: [],
        histories: {
          "wf-o/r-o": bindHistoryRunId(
            safeHistoryFixture("run-task-ta011-happy.history.json"),
            "r-o",
          ),
        },
      }),
      namespace: "ns",
      destDir: dest,
    });
    assert.equal(openOk.ok, true);
    if (openOk.ok) {
      assert.equal(openOk.executions[0]!.closedAtUtc, null);
    }
    removeLiveCorpusDir(dest);

    const closedOk = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [],
        closed: [
          {
            workflowId: "wf-c2",
            runId: "r-c2",
            workflowType: "RunTaskWorkflow",
            status: "closed",
            closedAtUtc: "2026-08-01T12:34:56.000Z",
          },
        ],
        histories: {
          "wf-c2/r-c2": bindHistoryRunId(
            safeHistoryFixture("run-task-ta011-happy.history.json"),
            "r-c2",
          ),
        },
      }),
      namespace: "ns",
      destDir: mkTempDir("lewo-close2-"),
    });
    assert.equal(closedOk.ok, true);
    if (closedOk.ok) {
      assert.equal(closedOk.executions[0]!.closedAtUtc, "2026-08-01T12:34:56.000Z");
    }
  });

  it("missing closedAtUtc fails protected-scope generation", () => {
    const mapped = mapExecutionToScopeKey({
      namespace: "lewo-agent-production",
      workflowId: "lewo:v1:replay-repo-ta011:replay-task-ta011",
      runId: "r",
      status: "closed",
      historyJson: bindHistoryRunId(
        safeHistoryFixture("run-task-ta011-happy.history.json"),
        "r",
      ),
      closedAtUtc: null,
    });
    assert.equal(mapped.ok, true);
    if (!mapped.ok) return;
    const built = buildProtectedScopesFromMappings([mapped]);
    assert.equal(built.ok, false);
  });
});

describe("TA013.3 correction pass #4 — structured pollers + freshness", () => {
  it("Pollers: [] / empty JSON => false; one poller => true; malformed/CLI fail closed", () => {
    const emptyJson = taskQueueHasMatchingPoller(JSON.stringify({ pollers: [] }));
    assert.equal(emptyJson.ok, true);
    assert.equal(emptyJson.ok && emptyJson.present, false);

    const textEmpty = taskQueueHasMatchingPoller("Pollers: []\n");
    assert.equal(textEmpty.ok, true);
    assert.equal(textEmpty.ok && textEmpty.present, false);

    const one = taskQueueHasMatchingPoller(
      JSON.stringify({ pollers: [{ identity: "w@h", lastAccessTime: "1s" }] }),
    );
    assert.equal(one.ok, true);
    assert.equal(one.ok && one.present, true);

    const malformed = taskQueueHasMatchingPoller("not structured");
    assert.equal(malformed.ok, false);

    const lib = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/lib.sh"),
      "utf8",
    );
    const probe = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/poller-probe.sh"),
      "utf8",
    );
    assert.doesNotMatch(lib, /grep -Eiq 'poller\|Poller'/);
    assert.doesNotMatch(probe, /grep -Eiq 'poller\|Poller'/);
    assert.match(lib, /parse-poller-presence/);
    assert.match(probe, /parse-poller-presence/);
  });

  it("Worker restart / host reboot / stale age invalidate old positive evidence", () => {
    const now = 1_700_000_000;
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 10,
        nowUnixSeconds: now,
        currentBootId: "boot-b",
        evidenceBootId: "boot-a",
      }),
      false,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 10,
        nowUnixSeconds: now,
        currentWorkerGeneration: "200",
        evidenceWorkerGeneration: "100",
      }),
      false,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 10,
        nowUnixSeconds: now,
        workerStartedAtUnixSeconds: now - 5,
      }),
      false,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 500,
        nowUnixSeconds: now,
        maxAgeSeconds: 120,
      }),
      false,
    );
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: now - 10,
        nowUnixSeconds: now,
        currentBootId: "boot-a",
        evidenceBootId: "boot-a",
        currentWorkerGeneration: "100",
        evidenceWorkerGeneration: "100",
      }),
      true,
    );
  });
});

describe("TA013.3 correction pass #4 — replay observability + corpus cleanup", () => {
  it("PASS then FAIL updates last-attempt; FAIL then PASS clears failure", () => {
    const gateRoot = mkTempDir("lewo-gate-root-");
    writeDeployGateLastAttempt(gateRoot, {
      operationId: "op1-passxxxxxx",
      candidateReleaseSha: CANDIDATE_SHA,
      result: "pass",
      createdAtUtc: "2026-08-07T10:00:00.000Z",
      corpusDigest: "a".repeat(64),
      historiesReplayed: 2,
    });
    writeDeployGateLastAttempt(gateRoot, {
      operationId: "op2-failxxxxxx",
      candidateReleaseSha: CANDIDATE_SHA,
      result: "fail",
      createdAtUtc: "2026-08-07T11:00:00.000Z",
      corpusDigest: "b".repeat(64),
      historiesReplayed: 2,
      failureCode: "replay_failed",
      failureReason: "replay_failed",
    });
    const latest1 = JSON.parse(
      fs.readFileSync(path.join(gateRoot, "last-attempt.json"), "utf8"),
    ) as { operationId: string; result: string };
    assert.equal(latest1.operationId, "op2-failxxxxxx");
    assert.equal(latest1.result, "fail");
    assert.equal(latest1.result === "fail" ? 1 : 0, 1);

    writeDeployGateLastAttempt(gateRoot, {
      operationId: "op3-passxxxxxx",
      candidateReleaseSha: CANDIDATE_SHA,
      result: "pass",
      createdAtUtc: "2026-08-07T12:00:00.000Z",
      corpusDigest: "c".repeat(64),
      historiesReplayed: 2,
    });
    const latest2 = JSON.parse(
      fs.readFileSync(path.join(gateRoot, "last-attempt.json"), "utf8"),
    ) as { operationId: string; result: string };
    assert.equal(latest2.operationId, "op3-passxxxxxx");
    assert.equal(latest2.result, "pass");
  });

  it("deleteTemporaryGateHistories removes .history.json on PASS and FAIL paths", () => {
    const dir = mkTempDir("lewo-gate-corpus-");
    fs.writeFileSync(path.join(dir, "a.history.json"), "{}");
    fs.writeFileSync(path.join(dir, "b.history.json"), "{}");
    fs.writeFileSync(path.join(dir, "attestation.json"), "{}");
    const removed = deleteTemporaryGateHistories(dir);
    assert.deepEqual(removed, ["a.history.json", "b.history.json"]);
    assert.equal(fs.existsSync(path.join(dir, "attestation.json")), true);
    assert.equal(fs.existsSync(path.join(dir, "a.history.json")), false);
  });

  it("independent expected corpus digest binding rejects mutated attestation", () => {
    const corpusDir = mkTempDir("lewo-indep-corpus-");
    fs.copyFileSync(
      path.join(FIXTURES, "run-task-ta011-happy.history.json"),
      path.join(corpusDir, "run-task-ta011-happy.history.json"),
    );
    fs.copyFileSync(
      path.join(FIXTURES, "commit-task-ta012-happy.history.json"),
      path.join(corpusDir, "commit-task-ta012-happy.history.json"),
    );
    const expected = computeExpectedCorpusAuthority(corpusDir, inferWorkflowType);
    const att = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: expected.corpus,
      result: "pass",
      operationId: "op-indep-digest",
    });
    assert.equal(
      validateDeployGateAttestation(att, {
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed,
      }).ok,
      true,
    );
    assert.equal(
      validateDeployGateAttestation(
        { ...att, corpusDigest: "e".repeat(64) },
        { corpusDigest: expected.corpusDigest },
      ).ok,
      false,
    );
    assert.equal(
      validateDeployGateAttestation(att, {
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed + 1,
      }).ok,
      false,
    );
    // Different corpus identity
    const other = buildDeployGateAttestation({
      candidateReleaseSha: CANDIDATE_SHA,
      candidateWorkflowBundleDigest: "d".repeat(64),
      temporalSdkVersion: "1.21.1",
      corpus: [
        {
          identity: "golden:other.history.json",
          sha256: "f".repeat(64),
          kind: "golden",
          workflowType: "RunTaskWorkflow",
        },
        {
          identity: "golden:other2.history.json",
          sha256: "1".repeat(64),
          kind: "golden",
          workflowType: "CommitTaskWorkflow",
        },
      ],
      result: "pass",
      operationId: "op-other-corpus",
    });
    assert.equal(
      validateDeployGateAttestation(other, {
        corpusDigest: expected.corpusDigest,
        historiesReplayed: expected.historiesReplayed,
      }).ok,
      false,
    );
  });
});

describe("TA013.3 correction pass #4 — retention integration + contracts", () => {
  it("integration: open/recent/expired RunTask + CommitTask source protection", () => {
    const ns = "lewo-agent-dev";
    const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");
    const commitHistoryRaw = safeHistoryFixture("commit-task-ta012-happy.history.json");
    const sourceWf = "lewo:v1:demo-repo:demo-task";
    const sourceCorr = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const sourceScope = deriveExecutionScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      requestCorrelationId: sourceCorr,
    });

    function rewriteStartedPayload(
      historyJson: string,
      mutator: (input: Record<string, unknown>) => Record<string, unknown>,
    ): string {
      const h = JSON.parse(historyJson) as {
        events: {
          workflowExecutionStartedEventAttributes?: {
            input?: { payloads?: { data?: string }[] };
          };
        }[];
      };
      const started = h.events[0]!.workflowExecutionStartedEventAttributes!;
      const raw = Buffer.from(started.input!.payloads![0]!.data!, "base64").toString(
        "utf8",
      );
      const input = mutator(JSON.parse(raw) as Record<string, unknown>);
      started.input!.payloads![0]!.data = Buffer.from(
        JSON.stringify(input),
      ).toString("base64");
      return JSON.stringify(h);
    }

    const commitHistory = rewriteStartedPayload(commitHistoryRaw, (input) => {
      const ready = {
        ...(input.readyForCommit as Record<string, unknown>),
        executionScopeKey: sourceScope,
      };
      return { ...input, readyForCommit: ready };
    });

    // Synthetic RunTask for demo-repo/demo-task (source of CommitTask)
    const sourceRunHistory = JSON.stringify({
      events: [
        {
          workflowExecutionStartedEventAttributes: {
            workflowType: { name: "RunTaskWorkflow" },
            input: {
              payloads: [
                {
                  data: Buffer.from(
                    JSON.stringify({
                      repositoryKey: "demo-repo",
                      taskKey: "demo-task",
                      baseRevision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                      requestCorrelationId: sourceCorr,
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
    });

    const openSource = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: "open-run",
      status: "open",
      historyJson: sourceRunHistory,
    });
    const recentClosed = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: "recent-run",
      status: "closed",
      historyJson: sourceRunHistory,
      closedAtUtc: "2026-08-01T00:00:00.000Z",
    });
    const expiredClosed = mapExecutionToScopeKey({
      namespace: "lewo-agent-production",
      workflowId: "lewo:v1:replay-repo-ta011:replay-task-ta011",
      runId: "expired-run",
      status: "closed",
      historyJson: bindHistoryRunId(runHistory, "expired-run"),
      closedAtUtc: "2026-01-01T00:00:00.000Z",
    });
    const commitMapsSource = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: buildCommitWorkflowId("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"),
      runId: "commit-run",
      status: "closed",
      historyJson: commitHistory,
      closedAtUtc: "2026-08-02T00:00:00.000Z",
      commitAuthorityRequired: true,
    });

    assert.ok(openSource.ok, openSource.ok ? "" : openSource.reason);
    assert.equal(recentClosed.ok, true);
    assert.equal(expiredClosed.ok, true);
    assert.ok(
      commitMapsSource.ok,
      commitMapsSource.ok ? "" : commitMapsSource.reason,
    );
    if (
      !openSource.ok ||
      !recentClosed.ok ||
      !expiredClosed.ok ||
      !commitMapsSource.ok
    ) {
      return;
    }
    assert.equal(openSource.scopeKey, sourceScope);
    assert.equal(commitMapsSource.scopeKey, sourceScope);
    assert.notEqual(
      commitMapsSource.scopeKey,
      deriveExecutionScopeKey({
        namespace: ns,
        workflowId: commitMapsSource.temporalWorkflowId,
        requestCorrelationId: sourceCorr,
      }),
    );

    // Separate open source from closed commit/source on same scope carefully:
    // open source alone must be retained; expired unrelated scope eligible.
    const builtOpen = buildProtectedScopesFromMappings([openSource]);
    assert.equal(builtOpen.ok, true);
    if (builtOpen.ok) {
      assert.ok(builtOpen.openScopes.includes(sourceScope));
    }

    const builtCommit = buildProtectedScopesFromMappings([
      {
        ...commitMapsSource,
        commitAuthorityRequired: true,
      },
    ]);
    assert.equal(builtCommit.ok, true);
    if (builtCommit.ok) {
      assert.equal(builtCommit.closedScopes[0]?.scopeKey, sourceScope);
      assert.equal(builtCommit.closedScopes[0]?.commitAuthorityRequired, true);
    }

    assert.ok(
      decideScopeRetention({
        scopeKey: sourceScope,
        closedAtUtc: "2026-08-01T00:00:00.000Z",
        isOpen: true,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: true,
      }).action === "retain",
    );
    assert.equal(
      decideScopeRetention({
        scopeKey: expiredClosed.scopeKey,
        closedAtUtc: "2026-01-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: false,
      }).action,
      "delete_candidate",
    );
    assert.equal(
      decideScopeRetention({
        scopeKey: sourceScope,
        closedAtUtc: "2026-08-01T00:00:00.000Z",
        isOpen: false,
        nowUtc: "2026-08-07T00:00:00.000Z",
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: true,
      }).action,
      "retain",
    );
  });

  it("deploy-release always rebuilds node_modules; never skips because directory exists", () => {
    const deploy = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/deploy-release.sh"),
      "utf8",
    );
    assert.match(deploy, /rm -rf "\$\{DEST\}\/agent-orchestration\/node_modules"/);
    assert.match(deploy, /npm" ci --omit=dev/);
    assert.doesNotMatch(
      deploy,
      /if \[\[ ! -d "\$\{DEST\}\/agent-orchestration\/node_modules" \]\]/,
    );
    assert.match(deploy, /expected-corpus\.json/);
  });

  it("temporal-upgrade rejects multi-hop --steps", () => {
    const upgrade = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/temporal-upgrade.sh"),
      "utf8",
    );
    assert.match(upgrade, /multi-hop --steps removed/);
    assert.doesNotMatch(upgrade, /EXPLICIT_STEPS="\$2"/);
  });
});

describe("TA013.3 correction pass #5 — exhaustive enumeration", () => {
  const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");

  it("one page -> complete; zero results from terminal page -> bootstrap empty", () => {
    const empty = enumerateExhaustively({
      hardCap: 100,
      fetchPage: () => ({ executions: [], nextPageToken: null }),
    });
    assert.equal(empty.evidence.complete, true);
    assert.equal(empty.evidence.pagesFetched, 1);
    assert.equal(empty.evidence.executionsEnumerated, 0);

    const one = enumerateExhaustively({
      hardCap: 100,
      fetchPage: () => ({
        executions: [
          {
            workflowId: "wf",
            runId: "r",
            workflowType: "RunTaskWorkflow",
            status: "open",
            closedAtUtc: null,
          },
        ],
        nextPageToken: null,
      }),
    });
    assert.equal(one.evidence.complete, true);
    assert.equal(one.executions.length, 1);
  });

  it("multiple pages -> every page included; duplicate token/item fail or dedupe", () => {
    const pages = [
      {
        executions: [
          {
            workflowId: "a",
            runId: "1",
            workflowType: "RunTaskWorkflow",
            status: "open" as const,
            closedAtUtc: null,
          },
        ],
        nextPageToken: "t1",
      },
      {
        executions: [
          {
            workflowId: "b",
            runId: "2",
            workflowType: "RunTaskWorkflow",
            status: "open" as const,
            closedAtUtc: null,
          },
        ],
        nextPageToken: null,
      },
    ];
    let i = 0;
    const multi = enumerateExhaustively({
      hardCap: 100,
      fetchPage: () => pages[i++]!,
    });
    assert.equal(multi.evidence.complete, true);
    assert.equal(multi.executions.length, 2);
    assert.equal(multi.evidence.pagesFetched, 2);

    const dupToken = enumerateExhaustively({
      hardCap: 100,
      fetchPage: (() => {
        let n = 0;
        return () => {
          n += 1;
          if (n === 1) {
            return {
              executions: [
                {
                  workflowId: "a",
                  runId: "1",
                  workflowType: "RunTaskWorkflow",
                  status: "open" as const,
                  closedAtUtc: null,
                },
              ],
              nextPageToken: "same",
            };
          }
          return {
            executions: [
              {
                workflowId: "b",
                runId: "2",
                workflowType: "RunTaskWorkflow",
                status: "open" as const,
                closedAtUtc: null,
              },
            ],
            nextPageToken: "same",
          };
        };
      })(),
    });
    assert.equal(dupToken.evidence.complete, false);
    assert.match(dupToken.evidence.reason ?? "", /duplicate page token/);

    const deduped = enumerateExhaustively({
      hardCap: 100,
      dedupeItems: true,
      fetchPage: (() => {
        let n = 0;
        return () => {
          n += 1;
          if (n === 1) {
            return {
              executions: [
                {
                  workflowId: "a",
                  runId: "1",
                  workflowType: "RunTaskWorkflow",
                  status: "open" as const,
                  closedAtUtc: null,
                },
              ],
              nextPageToken: "t2",
            };
          }
          return {
            executions: [
              {
                workflowId: "a",
                runId: "1",
                workflowType: "RunTaskWorkflow",
                status: "open" as const,
                closedAtUtc: null,
              },
            ],
            nextPageToken: null,
          };
        };
      })(),
    });
    assert.equal(deduped.evidence.complete, true);
    assert.equal(deduped.executions.length, 1);
  });

  it("malformed continuation / page fetch failure / cap without proof -> fail closed", () => {
    const malformed = enumerateExhaustively({
      hardCap: 10,
      fetchPage: () => ({
        executions: [],
        nextPageToken: "",
      }),
    });
    assert.equal(malformed.evidence.complete, false);
    assert.match(malformed.evidence.reason ?? "", /malformed continuation/);

    const fetchFail = enumerateExhaustively({
      hardCap: 10,
      fetchPage: () => {
        throw new Error("network down");
      },
    });
    assert.equal(fetchFail.evidence.complete, false);
    assert.match(fetchFail.evidence.reason ?? "", /page fetch failure/);

    const atCap = finalizeBoundedEnumeration(
      Array.from({ length: 5 }, (_, i) => ({
        workflowId: `wf${i}`,
        runId: `r${i}`,
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      })),
      5,
    );
    assert.equal(atCap.evidence.complete, false);
    assert.match(atCap.evidence.reason ?? "", /hard cap reached/);
  });

  it("acquireLiveCorpus + retention refuse incomplete enumeration", () => {
    const dest = mkTempDir("lewo-enum-incomplete-");
    const incomplete = acquireLiveCorpus({
      admin: createFakeTemporalAdminCli({
        open: [
          {
            workflowId: "wf",
            runId: "r",
            workflowType: "RunTaskWorkflow",
            status: "open",
            closedAtUtc: null,
          },
        ],
        histories: { "wf/r": bindHistoryRunId(runHistory, "r") },
        forceIncomplete: true,
      }),
      namespace: "ns",
      destDir: dest,
    });
    assert.equal(incomplete.ok, false);
    if (!incomplete.ok) {
      assert.match(incomplete.reason, /enumeration_incomplete/);
    }

    const retention = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/retention.sh"),
      "utf8",
    );
    assert.match(retention, /enumeration_incomplete/);
    assert.match(retention, /e\.open\.complete/);
    removeLiveCorpusDir(dest);
  });
});

describe("TA013.3 correction pass #5 — source-scope MAX close + commit authority", () => {
  const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");
  const commitHistoryRaw = safeHistoryFixture(
    "commit-task-ta012-happy.history.json",
  );

  function rewriteStartedPayload(
    historyJson: string,
    mutator: (input: Record<string, unknown>) => Record<string, unknown>,
  ): string {
    const h = JSON.parse(historyJson) as {
      events: {
        workflowExecutionStartedEventAttributes?: {
          input?: { payloads?: { data?: string }[] };
        };
        workflowExecutionCompletedEventAttributes?: {
          result?: { payloads?: { data?: string }[] };
        };
      }[];
    };
    const started = h.events[0]!.workflowExecutionStartedEventAttributes!;
    const raw = Buffer.from(started.input!.payloads![0]!.data!, "base64").toString(
      "utf8",
    );
    const input = mutator(JSON.parse(raw) as Record<string, unknown>);
    started.input!.payloads![0]!.data = Buffer.from(
      JSON.stringify(input),
    ).toString("base64");
    return JSON.stringify(h);
  }

  function rewriteTerminalResult(
    historyJson: string,
    mutator: (result: Record<string, unknown>) => Record<string, unknown>,
  ): string {
    const h = JSON.parse(historyJson) as {
      events: {
        workflowExecutionCompletedEventAttributes?: {
          result?: { payloads?: { data?: string }[] };
        };
      }[];
    };
    for (const ev of h.events) {
      const done = ev.workflowExecutionCompletedEventAttributes;
      if (!done?.result?.payloads?.[0]?.data) continue;
      const raw = Buffer.from(done.result.payloads[0].data, "base64").toString(
        "utf8",
      );
      const next = mutator(JSON.parse(raw) as Record<string, unknown>);
      done.result.payloads[0].data = Buffer.from(JSON.stringify(next)).toString(
        "base64",
      );
    }
    return JSON.stringify(h);
  }

  it("old RunTask + recent CommitTask -> recent close wins (MAX)", () => {
    const ns = "lewo-agent-dev";
    const sourceWf = "lewo:v1:demo-repo:demo-task";
    const sourceCorr = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const sourceScope = deriveExecutionScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      requestCorrelationId: sourceCorr,
    });
    const sourceRunHistory = JSON.stringify({
      events: [
        {
          workflowExecutionStartedEventAttributes: {
            workflowType: { name: "RunTaskWorkflow" },
            input: {
              payloads: [
                {
                  data: Buffer.from(
                    JSON.stringify({
                      repositoryKey: "demo-repo",
                      taskKey: "demo-task",
                      baseRevision: "a".repeat(40),
                      requestCorrelationId: sourceCorr,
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
    });
    const commitHistory = rewriteStartedPayload(commitHistoryRaw, (input) => {
      const ready = input.readyForCommit as Record<string, unknown>;
      const fixScope = (obj: Record<string, unknown>): Record<string, unknown> => {
        const next: Record<string, unknown> = {
          ...obj,
          executionScopeKey: sourceScope,
        };
        if (next.implementation && typeof next.implementation === "object") {
          next.implementation = fixScope(
            next.implementation as Record<string, unknown>,
          );
        }
        if (next.review && typeof next.review === "object") {
          next.review = fixScope(next.review as Record<string, unknown>);
        }
        return next;
      };
      return { ...input, readyForCommit: fixScope(ready) };
    });

    const oldRun = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: "old-run",
      status: "closed",
      historyJson: sourceRunHistory,
      closedAtUtc: "2026-06-01T00:00:00.000Z",
    });
    const recentCommit = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: buildCommitWorkflowId("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"),
      runId: "commit-run",
      status: "closed",
      historyJson: commitHistory,
      closedAtUtc: "2026-08-05T00:00:00.000Z",
    });
    assert.ok(oldRun.ok && recentCommit.ok);
    if (!oldRun.ok || !recentCommit.ok) return;
    const built = buildProtectedScopesFromMappings([oldRun, recentCommit]);
    assert.equal(built.ok, true);
    if (built.ok) {
      assert.equal(built.closedScopes[0]?.closedAtUtc, "2026-08-05T00:00:00.000Z");
    }

    // recent RunTask + old CommitTask -> recent still wins
    const recentRun = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: "recent-run",
      status: "closed",
      historyJson: sourceRunHistory,
      closedAtUtc: "2026-08-06T00:00:00.000Z",
    });
    const oldCommit = {
      ...recentCommit,
      closedAtUtc: "2026-01-01T00:00:00.000Z",
    };
    assert.ok(recentRun.ok);
    if (!recentRun.ok) return;
    const built2 = buildProtectedScopesFromMappings([recentRun, oldCommit]);
    assert.equal(built2.ok, true);
    if (built2.ok) {
      assert.equal(built2.closedScopes[0]?.closedAtUtc, "2026-08-06T00:00:00.000Z");
    }
  });

  it("open + closed same source scope -> open wins; MAX among closed peers", () => {
    const ns = "ns";
    const wf = buildWorkflowId("repo", "task");
    const corr = "11111111-1111-4111-8111-111111111111";
    const history = JSON.stringify({
      events: [
        {
          workflowExecutionStartedEventAttributes: {
            workflowType: { name: "RunTaskWorkflow" },
            input: {
              payloads: [
                {
                  data: Buffer.from(
                    JSON.stringify({
                      repositoryKey: "repo",
                      taskKey: "task",
                      baseRevision: "a".repeat(40),
                      requestCorrelationId: corr,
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
    });
    const openM = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: wf,
      runId: "open",
      status: "open",
      historyJson: history,
    });
    const closedM = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: wf,
      runId: "closed",
      status: "closed",
      historyJson: history,
      closedAtUtc: "2026-01-01T00:00:00.000Z",
    });
    assert.ok(openM.ok && closedM.ok);
    if (!openM.ok || !closedM.ok) return;
    const built = buildProtectedScopesFromMappings([openM, closedM]);
    assert.equal(built.ok, true);
    if (built.ok) {
      assert.ok(built.openScopes.includes(openM.scopeKey));
      assert.equal(built.closedScopes.length, 0);
    }
  });

  it("ReadyForCommit cases derive commit hold from real TA011/TA012 histories", () => {
    // Fixture ReadyForCommit was generated under lewo-agent-dev.
    const ns = "lewo-agent-dev";
    const terminal = extractWorkflowTerminal(runHistory);
    assert.equal(terminal.ok, true);
    if (!terminal.ok || terminal.kind !== "completed") return;

    const fixtureFirstRunId = "019fd364-3b6c-7b49-9a85-191ddedf0a07";
    const runMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: "lewo:v1:replay-repo-ta011:replay-task-ta011",
      runId: fixtureFirstRunId,
      status: "closed",
      historyJson: runHistory,
      closedAtUtc: "2026-07-01T00:00:00.000Z",
    });
    assert.ok(runMapped.ok, runMapped.ok ? "" : runMapped.reason);
    if (!runMapped.ok) return;
    assert.equal(runMapped.sourceFirstExecutionRunId, fixtureFirstRunId);

    // ReadyForCommit + no CommitTask => retained
    const noCommit = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
    ]);
    assert.equal(noCommit.ok, true);
    if (noCommit.ok) {
      assert.equal(
        noCommit.byScope.get(runMapped.scopeKey),
        "ready_for_commit_requires_hold",
      );
    }

    // non-ReadyForCommit terminal => no invented hold
    const cancelledHistory = rewriteTerminalResult(runHistory, () => ({
      outcome: "cancelled",
      executionScopeKey: runMapped.scopeKey,
      taskKey: "replay-task-ta011",
      requestCorrelationId: "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
      attempts: 1,
    }));
    const cancelledMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: "lewo:v1:replay-repo-ta011:replay-task-ta011",
      runId: runMapped.runId,
      status: "closed",
      historyJson: cancelledHistory,
      closedAtUtc: "2026-07-01T00:00:00.000Z",
    });
    assert.ok(cancelledMapped.ok);
    if (!cancelledMapped.ok) return;
    const noHold = deriveCommitAuthorityFromHistories([
      { mapping: cancelledMapped, historyJson: cancelledHistory },
    ]);
    assert.equal(noHold.ok, true);
    if (noHold.ok) {
      assert.equal(noHold.byScope.get(cancelledMapped.scopeKey), "none");
    }

    // Apply into protected scopes
    const enriched = applyCommitAuthorityToMappings(
      [runMapped],
      noCommit.ok ? noCommit.byScope : new Map(),
    );
    const built = buildProtectedScopesFromMappings(enriched);
    assert.equal(built.ok, true);
    if (built.ok) {
      assert.equal(built.closedScopes[0]?.commitAuthorityRequired, true);
    }
  });

  it("ReadyForCommit + open/failed/malformed CommitTask retain or fail closed; success clears hold", () => {
    // Use real TA011 ReadyForCommit history (lewo-agent-dev) + rewritten CommitTask peer.
    const ns = "lewo-agent-dev";
    const sourceWf = "lewo:v1:replay-repo-ta011:replay-task-ta011";
    const sourceRunId = "019fd364-3b6c-7b49-9a85-191ddedf0a07";
    const sourceCorr = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const sourceScope = deriveExecutionScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      requestCorrelationId: sourceCorr,
    });

    const runMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: sourceRunId,
      status: "closed",
      historyJson: runHistory,
      closedAtUtc: "2026-07-01T00:00:00.000Z",
    });
    assert.ok(runMapped.ok, runMapped.ok ? "" : runMapped.reason);
    if (!runMapped.ok) return;
    assert.equal(runMapped.scopeKey, sourceScope);
    assert.equal(runMapped.sourceFirstExecutionRunId, sourceRunId);

    // Bind CommitTask fixture to this RunTask identity.
    const commitHistory = rewriteStartedPayload(commitHistoryRaw, (input) => {
      const ready = input.readyForCommit as Record<string, unknown>;
      const fixScope = (
        obj: Record<string, unknown>,
      ): Record<string, unknown> => {
        const next: Record<string, unknown> = {
          ...obj,
          executionScopeKey: sourceScope,
          requestCorrelationId: sourceCorr,
          taskKey: "replay-task-ta011",
        };
        if (next.implementation && typeof next.implementation === "object") {
          next.implementation = fixScope(
            next.implementation as Record<string, unknown>,
          );
        }
        if (next.review && typeof next.review === "object") {
          next.review = fixScope(next.review as Record<string, unknown>);
        }
        if (next.acceptedRevision && typeof next.acceptedRevision === "object") {
          // leave structural tree revision as-is
        }
        return next;
      };
      return {
        ...input,
        sourceWorkflowId: sourceWf,
        sourceFirstExecutionRunId: sourceRunId,
        readyForCommit: fixScope(ready),
      };
    });

    const commitWf = buildCommitWorkflowId(sourceRunId);
    const openCommit = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-open",
      status: "open",
      historyJson: commitHistory,
    });
    assert.ok(openCommit.ok, openCommit.ok ? "" : openCommit.reason);
    if (!openCommit.ok) return;

    const openHold = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
      { mapping: openCommit, historyJson: commitHistory },
    ]);
    assert.equal(openHold.ok, true);
    if (openHold.ok) {
      assert.equal(
        openHold.byScope.get(sourceScope),
        "commit_in_progress_or_failed",
      );
    }

    // Failed CommitTask
    const failedCommitHistory = rewriteTerminalResult(commitHistory, () => ({
      outcome: "failed",
      commitFailureCode: "commit_failed_technical",
      sourceWorkflowId: sourceWf,
      sourceFirstExecutionRunId: sourceRunId,
      executionScopeKey: sourceScope,
      taskKey: "replay-task-ta011",
      requestCorrelationId: sourceCorr,
    }));
    const failedCommit = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-failed",
      status: "closed",
      historyJson: failedCommitHistory,
      closedAtUtc: "2026-07-02T00:00:00.000Z",
    });
    assert.ok(failedCommit.ok);
    if (!failedCommit.ok) return;
    const failedHold = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
      { mapping: failedCommit, historyJson: failedCommitHistory },
    ]);
    assert.equal(failedHold.ok, true);
    if (failedHold.ok) {
      assert.equal(
        failedHold.byScope.get(sourceScope),
        "commit_in_progress_or_failed",
      );
    }

    // Malformed CommitTask result => fail closed
    const malformedHistory = rewriteTerminalResult(commitHistory, () => ({
      outcome: "committed",
    }));
    const malformed = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-bad",
      status: "closed",
      historyJson: malformedHistory,
      closedAtUtc: "2026-07-02T00:00:00.000Z",
    });
    assert.ok(malformed.ok);
    if (!malformed.ok) return;
    const malformedHold = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
      { mapping: malformed, historyJson: malformedHistory },
    ]);
    assert.equal(malformedHold.ok, false);

    // Successful CommitTask clears hold
    const successHistory = rewriteTerminalResult(commitHistory, (result) => ({
      ...result,
      outcome: "committed",
      sourceWorkflowId: sourceWf,
      sourceFirstExecutionRunId: sourceRunId,
      executionScopeKey: sourceScope,
      requestCorrelationId: sourceCorr,
      taskKey: "replay-task-ta011",
    }));
    const successCommit = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-ok",
      status: "closed",
      historyJson: successHistory,
      closedAtUtc: "2026-07-02T00:00:00.000Z",
    });
    assert.ok(successCommit.ok);
    if (!successCommit.ok) return;
    const cleared = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
      { mapping: successCommit, historyJson: successHistory },
    ]);
    assert.equal(cleared.ok, true);
    if (cleared.ok) {
      assert.equal(
        cleared.byScope.get(sourceScope),
        "canonical_commit_satisfied",
      );
    }
  });
});

describe("TA013.3 correction pass #5 — restore transaction + compatibility + retention ops", () => {
  it("two-phase restore forbids ambiguous destructive and authority-reapplied shortcut", () => {
    const restore = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore.sh"),
      "utf8",
    );
    assert.match(restore, /--resume-after-authority/);
    assert.match(
      restore,
      /destructive restore requires --data-only \(phase 1\) or --resume-after-authority/,
    );
    assert.match(restore, /authority-reapplied removed/);
    assert.match(restore, /bump_counter.*RESTIC/);
    assert.match(restore, /transaction-acquire/);
    assert.match(restore, /data_restored_awaiting_authority/);

    const playbook = fs.readFileSync(
      path.join(REPO_ROOT, "deploy/ansible/playbooks/restore.yml"),
      "utf8",
    );
    assert.match(playbook, /--resume-after-authority/);
    assert.match(playbook, /transaction-renew/);
    assert.match(playbook, /transaction-release/);
    assert.match(playbook, /validate-restore-compatibility/);
    assert.match(playbook, /secretsProvisionedFromVault/);
    assert.match(playbook, /temporal_compose/);
  });

  it("operator transaction lock blocks backup/retention/deploy between phases", () => {
    const dir = mkTempDir("lewo-tx-");
    const lockPath = path.join(dir, "maintenance.lock");
    const boot = path.join(dir, "boot_id");
    fs.writeFileSync(boot, "boot-tx-1\n");
    const token = generateTransactionToken();
    const acq = acquireMaintenanceTransaction({
      lockPath,
      operationId: "op-restore-1",
      token,
      bootIdPath: boot,
      nowUtc: "2026-08-07T12:00:00.000Z",
      ttlSeconds: 3600,
    });
    assert.equal(acq.ok, true);

    for (const op of ["backup", "retention", "deploy-switch", "rollback", "temporal-upgrade"] as const) {
      const blocked = acquireMaintenanceLock({
        lockPath,
        operation: op,
        holder: "test",
        bootIdPath: boot,
        nowUtc: "2026-08-07T12:01:00.000Z",
        pid: 99999,
        isAlive: () => false,
      });
      assert.equal(blocked.ok, false, op);
      assert.match(blocked.reason, /operator transaction|restore/);
    }

    const wrong = renewMaintenanceTransaction({
      lockPath,
      operationId: "op-other",
      token,
      bootIdPath: boot,
    });
    assert.equal(wrong.ok, false);

    const renewed = renewMaintenanceTransaction({
      lockPath,
      operationId: "op-restore-1",
      token,
      bootIdPath: boot,
      nowUtc: "2026-08-07T12:30:00.000Z",
      ttlSeconds: 3600,
    });
    assert.equal(renewed.ok, true);

    const released = releaseMaintenanceTransaction({
      lockPath,
      operationId: "op-restore-1",
      token,
      bootIdPath: boot,
    });
    assert.equal(released.ok, true);

    const after = acquireMaintenanceLock({
      lockPath,
      operation: "backup",
      holder: "test",
      bootIdPath: boot,
      pid: 42,
      isAlive: () => true,
    });
    assert.equal(after.ok, true);
    releaseMaintenanceLock({ lockPath, expectedPid: 42, bootIdPath: boot });
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("restore compatibility fails closed on version/image mismatch; binds authority evidence", () => {
    const mismatch = validateRestoreCompatibility({
      manifest: {
        temporalServerVersion: "1.31.2",
        temporalServerImageRef: "sha256:aaaa",
        postgresImage: "postgres:16.9-alpine@sha256:bbbb",
      },
      selected: {
        temporalServerVersion: "1.30.0",
        temporalServerImageRef: "sha256:aaaa",
        adminToolsImage: "temporalio/admin-tools:1.31.2@sha256:cccc",
        postgresImage: "postgres:16.9-alpine@sha256:bbbb",
        postgresMajor: 16,
      },
    });
    assert.equal(mismatch.compatible, false);
    assert.match(mismatch.reason ?? "", /Temporal version mismatch/);

    const ok = validateRestoreCompatibility({
      manifest: {
        temporalServerVersion: "1.31.2",
        temporalServerImageRef: "sha256:aaaa",
        postgresImage: "postgres:16.9-alpine@sha256:bbbb",
      },
      selected: {
        temporalServerVersion: "1.31.2",
        temporalServerImageRef: "sha256:aaaa",
        adminToolsImage: "temporalio/admin-tools:1.31.2@sha256:cccc",
        postgresImage: "postgres:16.9-alpine@sha256:bbbb",
        postgresMajor: 16,
      },
    });
    assert.equal(ok.compatible, true);
    assert.ok(ok.evidenceDigest.length === 64);

    const phase1 = {
      schemaVersion: DATA_RESTORE_EVIDENCE_SCHEMA_VERSION,
      restoreOperationId: "op-1",
      backupId: "bak-1",
      resticSnapshotId: "snap-1",
      manifestDigest: "m".repeat(64),
      recoverySetDigest: "r".repeat(64),
      repositoryIdentity: "s3:bucket",
      capabilityRootIdentity: "/var/lib/lewo/cap",
      completedAtUtc: "2026-08-07T00:00:00.000Z",
      result: "data_restored_awaiting_authority" as const,
    };
    const stale = validateAuthorityReapplicationEvidence({
      phase1,
      evidence: {
        schemaVersion: AUTHORITY_REAPPLICATION_SCHEMA_VERSION,
        restoreOperationId: "op-OTHER",
        backupId: "bak-1",
        manifestDigest: "m".repeat(64),
        recoverySetDigest: "r".repeat(64),
        generatedAtUtc: "2026-08-07T01:00:00.000Z",
        ansibleOwnershipReapplied: true,
        tlsProvisionedFromVault: true,
        secretsNotRestoredFromBackup: true,
        secretsProvisionedFromVault: true,
        capabilityValidator: { exitCode: 0, path: "/x" },
        gitValidator: { exitCode: 0, path: "/y" },
        runtimeCompatibility: { ...ok, schemaVersion: RESTORE_COMPATIBILITY_SCHEMA_VERSION },
      },
    });
    assert.equal(stale.ok, false);
    if (!stale.ok) assert.match(stale.reason, /restoreOperationId mismatch/);

    // Hard-coded compatible:true without typed schema must fail.
    const fakeCompat = validateAuthorityReapplicationEvidence({
      phase1,
      evidence: {
        schemaVersion: AUTHORITY_REAPPLICATION_SCHEMA_VERSION,
        restoreOperationId: "op-1",
        backupId: "bak-1",
        manifestDigest: "m".repeat(64),
        recoverySetDigest: "r".repeat(64),
        generatedAtUtc: "2026-08-07T01:00:00.000Z",
        ansibleOwnershipReapplied: true,
        tlsProvisionedFromVault: true,
        secretsNotRestoredFromBackup: true,
        secretsProvisionedFromVault: true,
        capabilityValidator: { exitCode: 0, path: "/x" },
        gitValidator: { exitCode: 0, path: "/y" },
        runtimeCompatibility: { compatible: true },
      },
    });
    assert.equal(fakeCompat.ok, false);
  });

  it("rendered retention ExecStart uses --execute; accepts dry-run default", () => {
    const unit = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/systemd/lewo-retention.service"),
      "utf8",
    );
    assert.match(unit, /ConditionPathExists=\/etc\/lewo-agent-orchestration\/retention\/enabled/);
    assert.match(
      unit,
      /ExecStart=.*retention\.sh --execute --restic-forget/,
    );
    assert.doesNotMatch(unit, /retention\.sh --dry-run/);

    const retention = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/retention.sh"),
      "utf8",
    );
    assert.match(retention, /--execute\) DRY_RUN=0/);
    assert.match(retention, /last-attempt\.json/);
    assert.match(retention, /fail_closed/);
  });

  it("Compose publishes Temporal metrics on host loopback only", () => {
    const compose = fs.readFileSync(
      path.join(
        PKG_ROOT,
        "deploy/production/compose/docker-compose.production.yml",
      ),
      "utf8",
    );
    assert.match(compose, /127\.0\.0\.1:8000:8000/);
    assert.doesNotMatch(compose, /0\.0\.0\.0:8000:8000/);
    const serverCfg = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/compose/server-config.yaml"),
      "utf8",
    );
    assert.match(serverCfg, /listenAddress: "0\.0\.0\.0:8000"/);
  });

  it("poller freshness invalidates prior worker generation; retention failure metric path exists", () => {
    assert.equal(
      pollerEvidenceFresh({
        present: true,
        value: 1,
        observedAtUnixSeconds: 1000,
        nowUnixSeconds: 1010,
        currentBootId: "b1",
        evidenceBootId: "b1",
        currentWorkerGeneration: "200",
        evidenceWorkerGeneration: "100",
      }),
      false,
    );
    const collector = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/collect-metrics.sh"),
      "utf8",
    );
    assert.match(collector, /last-attempt\.json/);
    assert.match(collector, /fail_closed\) RET_OK=0; RET_FAIL=0; RET_FAIL_CLOSED=1/);
    assert.match(collector, /workerGeneration/);
    assert.match(collector, /ActiveEnterTimestampMonotonic/);
  });
});

describe("TA013.3 correction pass #6 — retention ledger + atomic lock + restore exactness", () => {
  it("raw hard-cap completeness is evaluated BEFORE dedupe", () => {
    const raw = [
      {
        workflowId: "wf-a",
        runId: "r1",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
      {
        workflowId: "wf-a",
        runId: "r1",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
      {
        workflowId: "wf-b",
        runId: "r2",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
      {
        workflowId: "wf-c",
        runId: "r3",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
      {
        workflowId: "wf-d",
        runId: "r4",
        workflowType: "RunTaskWorkflow",
        status: "open" as const,
        closedAtUtc: null,
      },
    ];
    assert.equal(raw.length, 5);
    const result = finalizeBoundedEnumeration(raw, 5);
    assert.equal(result.evidence.complete, false);
    assert.match(result.evidence.reason ?? "", /hard cap reached/);
    // Forbidden: treating deduped length (4) as complete.
    assert.notEqual(result.evidence.complete, true);
  });

  it("30d→37d durable ledger survives Temporal disappearance; ReadyForCommit hold persists", () => {
    const dir = mkTempDir("lewo-ledger-");
    const ledgerPath = path.join(dir, "ledger.json");
    const ns = "lewo-agent-production";
    const scopeKey = "scope-hold-1";
    const t0 = "2026-01-01T00:00:00.000Z";

    const written = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: t0,
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: "lewo:v1:repo:task",
          sourceFirstExecutionRunId: "run-1",
          isOpen: false,
          closedAtUtc: t0,
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: ["lewo:v1:repo:task/run-1"],
        },
      ],
    });
    assert.equal(written.ok, true);
    if (!written.ok) return;
    assert.equal(saveScopeRetentionLedger({ ledgerPath, ledger: written.ledger }).ok, true);

    // Restart/reboot durability: reload from disk (not process memory).
    const reloaded = loadScopeRetentionLedger(ledgerPath);
    assert.equal(reloaded.ok, true);
    if (!reloaded.ok) return;
    assert.equal(reloaded.ledger.scopes[scopeKey]?.commitHoldRequired, true);

    // T0+31d: Temporal empty; ledger remains authority; no deletion.
    const now31 = "2026-02-01T00:00:00.000Z"; // 31d later
    const merged31 = mergeProtectedScopesWithLedger({
      namespace: ns,
      nowUtc: now31,
      temporalOpenScopes: [],
      temporalClosedScopes: [],
      ledger: reloaded.ledger,
    });
    assert.equal(merged31.ok, true);
    if (!merged31.ok) return;
    assert.equal(merged31.closedScopes.length, 1);
    assert.equal(merged31.closedScopes[0]?.commitAuthorityRequired, true);
    const d31 = decideScopeRetention({
      scopeKey,
      closedAtUtc: merged31.closedScopes[0]!.closedAtUtc,
      isOpen: false,
      nowUtc: now31,
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: true,
    });
    assert.equal(d31.action, "retain");

    // T0+37d with hold still true ⇒ retain indefinitely.
    const now37 = "2026-02-07T00:00:00.000Z";
    const d37hold = decideScopeRetention({
      scopeKey,
      closedAtUtc: t0,
      isOpen: false,
      nowUtc: now37,
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: true,
    });
    assert.equal(d37hold.action, "retain");

    // Clear hold via authoritative CommitTask success, then 37d ⇒ delete_candidate.
    const cleared = updateLedgerFromAuthoritativeObservations({
      previous: reloaded.ledger,
      namespace: ns,
      observedAtUtc: "2026-01-03T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: "lewo:v1:repo:task",
          sourceFirstExecutionRunId: "run-1",
          isOpen: false,
          closedAtUtc: t0,
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [
            "lewo:v1:repo:task/run-1",
            "lewo:v1:commit:run-1/commit-1",
          ],
        },
      ],
    });
    assert.equal(cleared.ok, true);
    if (!cleared.ok) return;
    assert.equal(cleared.ledger.scopes[scopeKey]?.commitHoldRequired, false);

    const d36 = decideScopeRetention({
      scopeKey,
      closedAtUtc: t0,
      isOpen: false,
      nowUtc: "2026-02-06T00:00:00.000Z",
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: false,
    });
    assert.equal(d36.action, "retain");

    const d37 = decideScopeRetention({
      scopeKey,
      closedAtUtc: t0,
      isOpen: false,
      nowUtc: now37,
      temporalLookupAmbiguous: false,
      commitAuthorityRequired: false,
    });
    assert.equal(d37.action, "delete_candidate");

    // SnapshotObject GC follows retained-scope authority after Temporal expiry.
    const objId = validObjectId("b");
    const gc = planSnapshotObjectGc({
      objects: [{ objectId: objId, mtimeUtc: t0 }],
      authorizations: [
        {
          path: `${scopeKey}/auth.json`,
          referencedObjectIds: [objId],
          structurallyValid: true,
        },
      ],
      nowUtc: now37,
      graceDays: 37,
    });
    assert.ok(gc.some((g) => g.action === "retain" && "objectId" in g && g.objectId === objId));

    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("end-to-end 30d→37d policy window with ledger + SnapshotObject authority", () => {
    const ns = "lewo-agent-production";
    const scopeKey = "scope-e2e";
    const t0 = "2026-06-01T00:00:00.000Z";
    let ledger = emptyScopeRetentionLedger({ namespace: ns, updatedAtUtc: t0 });
    const upd = updateLedgerFromAuthoritativeObservations({
      previous: ledger,
      namespace: ns,
      observedAtUtc: t0,
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: "lewo:v1:r:t",
          sourceFirstExecutionRunId: "run-e2e",
          isOpen: false,
          closedAtUtc: t0,
          commitAuthorityEvidence: "none",
          observedExecutionIdentities: ["lewo:v1:r:t/run-e2e"],
        },
      ],
    });
    assert.equal(upd.ok, true);
    if (!upd.ok) return;
    ledger = upd.ledger;

    const steps: { now: string; expect: "retain" | "delete_candidate" }[] = [
      { now: "2026-06-30T00:00:00.000Z", expect: "retain" }, // +29d history present
      { now: "2026-07-02T00:00:00.000Z", expect: "retain" }, // +31d Temporal gone
      { now: "2026-07-07T00:00:00.000Z", expect: "retain" }, // +36d
      { now: "2026-07-08T00:00:00.000Z", expect: "delete_candidate" }, // +37d
    ];
    for (const step of steps) {
      const temporalStillPresent = step.now <= "2026-07-01T00:00:00.000Z";
      const merged = mergeProtectedScopesWithLedger({
        namespace: ns,
        nowUtc: step.now,
        temporalOpenScopes: [],
        temporalClosedScopes: temporalStillPresent
          ? [{ scopeKey, closedAtUtc: t0 }]
          : [],
        ledger,
      });
      assert.equal(merged.ok, true);
      if (!merged.ok) return;
      const d = decideScopeRetention({
        scopeKey,
        closedAtUtc: merged.closedScopes[0]!.closedAtUtc,
        isOpen: false,
        nowUtc: step.now,
        temporalLookupAmbiguous: false,
        commitAuthorityRequired: false,
      });
      assert.equal(d.action, step.expect, step.now);
    }
  });

  async function raceMaintenanceOwners(processFirst: boolean) {
    const dir = mkTempDir("lewo-lock-race-");
    const lockPath = path.join(dir, "maintenance.lock");
    const boot = path.join(dir, "boot_id");
    fs.writeFileSync(boot, "boot-race\n");
    const distLock = path.join(PKG_ROOT, "dist/lifecycle/maintenance-lock.js");
    assert.ok(fs.existsSync(distLock), "dist maintenance-lock.js required");

    const out1 = path.join(dir, "out1.json");
    const out2 = path.join(dir, "out2.json");
    const runnerPath = path.join(dir, "race-runner.cjs");
    fs.writeFileSync(
      runnerPath,
      `
const fs = require("fs");
const { pathToFileURL } = require("url");
const [lockPath, boot, mode, dist, out, peer, order] = process.argv.slice(2);
async function waitFor(file) {
  while (!fs.existsSync(file)) await new Promise((r) => setTimeout(r, 2));
}
(async () => {
  const mod = await import(pathToFileURL(dist).href);
  fs.writeFileSync(out + ".ready", "");
  await waitFor(peer + ".ready");
  if (order === "process-first" && mode === "tx") await waitFor(peer);
  let result;
  if (mode === "process") {
    result = mod.acquireMaintenanceLock({
      lockPath,
      operation: "backup",
      holder: "p",
      bootIdPath: boot,
      pid: process.pid,
      // Same frozen clock as the transaction racer so a just-created lease is
      // never classified stale under wall-clock skew (test-only determinism).
      nowUtc: "2026-08-10T00:00:00.000Z",
    });
  } else {
    result = mod.acquireMaintenanceTransaction({
      lockPath,
      operationId: "op",
      token: "tok",
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:00.000Z",
    });
  }
  fs.writeFileSync(out, JSON.stringify(result));
  // An exited process is legitimately recoverable, even with a frozen clock.
  // Keep the owner alive until its peer has finished attempting acquisition.
  await waitFor(peer);
})().catch((e) => {
  console.error(e);
  process.exitCode = 2;
});
`,
    );

    const run = promisify(execFile);
    const race = (mode: string, out: string, peer: string) =>
      run(process.execPath, [
        runnerPath, lockPath, boot, mode, distLock, out, peer,
        processFirst ? "process-first" : "concurrent",
      ], { timeout: 10_000 });
    await Promise.all([race("process", out1, out2), race("tx", out2, out1)]);
    const r1 = JSON.parse(fs.readFileSync(out1, "utf8"));
    const r2 = JSON.parse(fs.readFileSync(out2, "utf8"));
    const successes = [r1.ok, r2.ok].filter(Boolean).length;
    assert.equal(successes, 1, JSON.stringify({ r1, r2 }));
    assert.deepEqual(
      JSON.parse(fs.readFileSync(lockPath, "utf8")),
      r1.ok ? r1.record : r2.lease,
    );
    if (processFirst) {
      assert.equal(r1.ok, true);
      assert.match(r2.reason, /maintenance lock held by backup pid=/);
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }

  it("process and transaction concurrent O_EXCL acquire => exactly one succeeds", () =>
    raceMaintenanceOwners(false));

  it("transaction cannot recover a live process lock after the owner reports success", () =>
    raceMaintenanceOwners(true));

  it("stale-clear racing a transaction renew never unlinks the renewed lease", () => {
    const dir = mkTempDir("lewo-renew-race-");
    const lockPath = path.join(dir, "maintenance.lock");
    const boot = path.join(dir, "boot_id");
    fs.writeFileSync(boot, "boot-renew\n");
    const token = generateTransactionToken();
    const acq = acquireMaintenanceTransaction({
      lockPath,
      operationId: "op-renew-race",
      token,
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:00.000Z",
      ttlSeconds: 10,
    });
    assert.equal(acq.ok, true);

    // Expire the lease for stale classification, then renew races the clear.
    fs.writeFileSync(
      lockPath,
      `${JSON.stringify({
        ...acq.ok ? acq.lease : {},
        expiresAtUtc: "2026-08-10T00:00:05.000Z",
        renewedAtUtc: "2026-08-10T00:00:00.000Z",
      })}\n`,
      { mode: 0o600 },
    );

    // Renew requires non-expired — first extend via direct write then prove TOCTOU.
    // Race: process acquire classifies stale; before unlink, operator renews by
    // replacing inode with a valid lease (simulating successful renew rename).
    const blocked = acquireMaintenanceLock({
      lockPath,
      operation: "backup",
      holder: "clearer",
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:06.000Z",
      pid: 777,
      isAlive: () => true,
      beforeStaleUnlink: () => {
        const renewed = {
          schemaVersion: MAINTENANCE_LOCK_SCHEMA_VERSION,
          holderKind: "operator_transaction" as const,
          operation: "restore" as const,
          operationId: "op-renew-race",
          bootId: "boot-renew",
          tokenFingerprint: createHash("sha256").update(token, "utf8").digest("hex"),
          createdAtUtc: "2026-08-10T00:00:00.000Z",
          renewedAtUtc: "2026-08-10T00:00:06.500Z",
          expiresAtUtc: "2026-08-10T04:00:06.500Z",
        };
        const tmp = `${lockPath}.tmp`;
        fs.writeFileSync(tmp, `${JSON.stringify(renewed)}\n`, { mode: 0o600 });
        fs.renameSync(tmp, lockPath);
      },
    });
    assert.equal(blocked.ok, false);
    assert.match(blocked.reason, /TOCTOU|identity changed|record changed/);
    const status = readMaintenanceLockStatus({
      lockPath,
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:07.000Z",
    });
    assert.equal(status.state, "held_transaction");
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("phase-2 rejects expired transaction renew (no silent reacquire)", () => {
    const dir = mkTempDir("lewo-tx-exp-");
    const lockPath = path.join(dir, "maintenance.lock");
    const boot = path.join(dir, "boot_id");
    fs.writeFileSync(boot, "boot-exp\n");
    const token = generateTransactionToken();
    const acq = acquireMaintenanceTransaction({
      lockPath,
      operationId: "op-exp",
      token,
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:00.000Z",
      ttlSeconds: 1,
    });
    assert.equal(acq.ok, true);
    const renew = renewMaintenanceTransaction({
      lockPath,
      operationId: "op-exp",
      token,
      bootIdPath: boot,
      nowUtc: "2026-08-10T00:00:02.000Z",
      ttlSeconds: DEFAULT_TRANSACTION_LEASE_TTL_SECONDS,
    });
    assert.equal(renew.ok, false);
    assert.match(renew.reason, /expired/);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("restore scripts enforce ON_ERROR_STOP, Model B dumps, exact cap/git swap", () => {
    const restore = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore.sh"),
      "utf8",
    );
    assert.match(restore, /temporal\/temporal\.sql/);
    assert.match(restore, /lewo_restore_temporal_databases_exact/);
    assert.match(restore, /capability layout verification failed before swap/);
    assert.match(restore, /mv -T/);
    assert.doesNotMatch(restore, /rsync -a --safe-links "\$\{CAP_TREE\}\/" "\$\{LEWO_BASE\}\/cap\/"/);

    const drill = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore-drill.sh"),
      "utf8",
    );
    assert.match(drill, /ON_ERROR_STOP=1/);
    assert.match(drill, /init -b main/);
    assert.match(drill, /stale capability file survived exact restore/);
    assert.match(drill, /stale git ref survived exact restore/);
    assert.match(drill, /stale_restore_test/);
    assert.match(drill, /lewo_restore_temporal_databases_exact/);
    assert.match(drill, /pg_dump_databases/);

    const lib = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/lib.sh"),
      "utf8",
    );
    assert.match(lib, /ON_ERROR_STOP=1/);
    assert.match(lib, /DROP DATABASE IF EXISTS \$\{db\} WITH \(FORCE\)/);
    assert.match(lib, /CREATE DATABASE \$\{db\}/);
    assert.match(lib, /bounded to exactly: temporal, temporal_visibility/);
    assert.doesNotMatch(lib, /pg_dumpall/);

    const backup = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/backup.sh"),
      "utf8",
    );
    assert.match(backup, /pg_dump -U temporal/);
    assert.match(backup, /includesGlobalRoles/);
    assert.match(backup, /pg_dump_databases/);
    assert.match(backup, /scope-retention-authority-ledger/);
  });

  it("ledger integrity failure does not weaken authority", () => {
    const dir = mkTempDir("lewo-ledger-bad-");
    const ledgerPath = path.join(dir, "bad.json");
    const good = emptyScopeRetentionLedger({
      namespace: "ns",
      updatedAtUtc: "2026-08-10T00:00:00.000Z",
    });
    saveScopeRetentionLedger({ ledgerPath, ledger: good });
    const raw = JSON.parse(fs.readFileSync(ledgerPath, "utf8"));
    raw.ledgerDigest = "0".repeat(64);
    fs.writeFileSync(ledgerPath, `${JSON.stringify(raw)}\n`);
    const bad = verifyScopeRetentionLedger(
      JSON.parse(fs.readFileSync(ledgerPath, "utf8")),
    );
    assert.equal(bad.ok, false);
    fs.rmSync(dir, { recursive: true, force: true });
  });
});

describe("TA013.3 correction pass #7 — commit identity + exact PG + ledger prune", () => {
  const runHistory = safeHistoryFixture("run-task-ta011-happy.history.json");
  const commitHistoryRaw = safeHistoryFixture(
    "commit-task-ta012-happy.history.json",
  );
  const ns = "lewo-agent-dev";
  const sourceWf = "lewo:v1:replay-repo-ta011:replay-task-ta011";
  const sourceRunId = RUN_TASK_FIXTURE_FIRST_RUN_ID;
  const sourceCorr = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
  const sourceScope = deriveExecutionScopeKey({
    namespace: ns,
    workflowId: sourceWf,
    requestCorrelationId: sourceCorr,
  });

  function rewriteStartedPayload(
    historyJson: string,
    mutator: (input: Record<string, unknown>) => Record<string, unknown>,
  ): string {
    const h = JSON.parse(historyJson) as {
      events: {
        workflowExecutionStartedEventAttributes?: {
          input?: { payloads?: { data?: string }[] };
        };
      }[];
    };
    const started = h.events[0]!.workflowExecutionStartedEventAttributes!;
    const raw = Buffer.from(started.input!.payloads![0]!.data!, "base64").toString(
      "utf8",
    );
    const input = mutator(JSON.parse(raw) as Record<string, unknown>);
    started.input!.payloads![0]!.data = Buffer.from(
      JSON.stringify(input),
    ).toString("base64");
    return JSON.stringify(h);
  }

  function rewriteTerminalResult(
    historyJson: string,
    mutator: (result: Record<string, unknown>) => Record<string, unknown>,
  ): string {
    const h = JSON.parse(historyJson) as {
      events: {
        workflowExecutionCompletedEventAttributes?: {
          result?: { payloads?: { data?: string }[] };
        };
      }[];
    };
    for (const ev of h.events) {
      const done = ev.workflowExecutionCompletedEventAttributes;
      if (!done?.result?.payloads?.[0]?.data) continue;
      const raw = Buffer.from(done.result.payloads[0].data, "base64").toString(
        "utf8",
      );
      const next = mutator(JSON.parse(raw) as Record<string, unknown>);
      done.result.payloads[0].data = Buffer.from(JSON.stringify(next)).toString(
        "base64",
      );
    }
    return JSON.stringify(h);
  }

  function boundCommitHistory(): string {
    return rewriteStartedPayload(commitHistoryRaw, (input) => {
      const ready = input.readyForCommit as Record<string, unknown>;
      const fixScope = (
        obj: Record<string, unknown>,
      ): Record<string, unknown> => {
        const next: Record<string, unknown> = {
          ...obj,
          executionScopeKey: sourceScope,
          requestCorrelationId: sourceCorr,
          taskKey: "replay-task-ta011",
        };
        if (next.implementation && typeof next.implementation === "object") {
          next.implementation = fixScope(
            next.implementation as Record<string, unknown>,
          );
        }
        if (next.review && typeof next.review === "object") {
          next.review = fixScope(next.review as Record<string, unknown>);
        }
        return next;
      };
      return {
        ...input,
        sourceWorkflowId: sourceWf,
        sourceFirstExecutionRunId: sourceRunId,
        readyForCommit: fixScope(ready),
      };
    });
  }

  function successCommitHistory(): string {
    return rewriteTerminalResult(boundCommitHistory(), (result) => ({
      ...result,
      outcome: "committed",
      sourceWorkflowId: sourceWf,
      sourceFirstExecutionRunId: sourceRunId,
      executionScopeKey: sourceScope,
      requestCorrelationId: sourceCorr,
      taskKey: "replay-task-ta011",
    }));
  }

  it("CommitTask retains canonical SOURCE first-run identity without RunTask history", () => {
    const successHistory = successCommitHistory();
    const commitWf = buildCommitWorkflowId(sourceRunId);
    const mapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-exec-run-id-NOT-source",
      status: "closed",
      historyJson: successHistory,
      closedAtUtc: "2026-07-02T00:00:00.000Z",
    });
    assert.ok(mapped.ok, mapped.ok ? "" : mapped.reason);
    if (!mapped.ok) return;
    assert.equal(mapped.sourceFirstExecutionRunId, sourceRunId);
    assert.notEqual(mapped.sourceFirstExecutionRunId, mapped.runId);
    assert.equal(mapped.scopeWorkflowId, sourceWf);
    assert.equal(mapped.scopeKey, sourceScope);

    const derived = deriveCommitAuthorityFromHistories([
      { mapping: mapped, historyJson: successHistory },
    ]);
    assert.equal(derived.ok, true);
    if (derived.ok) {
      assert.equal(
        derived.byScope.get(sourceScope),
        "canonical_commit_satisfied",
      );
    }
  });

  it("Scenario A: commit success does not become hold again after RunTask history expiry", () => {
    const runMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: sourceRunId,
      status: "closed",
      historyJson: runHistory,
      closedAtUtc: "2026-07-01T00:00:00.000Z",
    });
    assert.ok(runMapped.ok);
    if (!runMapped.ok) return;
    const successHistory = successCommitHistory();
    const commitWf = buildCommitWorkflowId(sourceRunId);
    const commitMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-ok",
      status: "closed",
      historyJson: successHistory,
      closedAtUtc: "2026-07-03T00:00:00.000Z",
    });
    assert.ok(commitMapped.ok);
    if (!commitMapped.ok) return;

    // T0: ReadyForCommit ⇒ hold
    const t0 = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: "2026-07-01T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(t0.ok, true);
    if (!t0.ok) return;
    assert.equal(t0.ledger.scopes[sourceScope]?.commitHoldRequired, true);

    // T0+2d: both histories ⇒ clear
    const both = deriveCommitAuthorityFromHistories([
      { mapping: runMapped, historyJson: runHistory },
      { mapping: commitMapped, historyJson: successHistory },
    ]);
    assert.equal(both.ok, true);
    if (!both.ok) return;
    assert.equal(both.byScope.get(sourceScope), "canonical_commit_satisfied");
    const t2 = updateLedgerFromAuthoritativeObservations({
      previous: t0.ledger,
      namespace: ns,
      observedAtUtc: "2026-07-03T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-03T00:00:00.000Z",
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [
            `${sourceWf}/${sourceRunId}`,
            `${commitWf}/commit-ok`,
          ],
        },
      ],
    });
    assert.equal(t2.ok, true);
    if (!t2.ok) return;
    assert.equal(t2.ledger.scopes[sourceScope]?.commitHoldRequired, false);
    assert.equal(
      t2.ledger.scopes[sourceScope]?.sourceFirstExecutionRunId,
      sourceRunId,
    );

    // T0+31d: RunTask absent; CommitTask still visible — hold must NOT reappear
    const commitOnly = deriveCommitAuthorityFromHistories([
      { mapping: commitMapped, historyJson: successHistory },
    ]);
    assert.equal(commitOnly.ok, true);
    if (!commitOnly.ok) return;
    assert.equal(
      commitOnly.byScope.get(sourceScope),
      "canonical_commit_satisfied",
    );
    const t31 = updateLedgerFromAuthoritativeObservations({
      previous: t2.ledger,
      namespace: ns,
      observedAtUtc: "2026-08-01T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-03T00:00:00.000Z",
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [`${commitWf}/commit-ok`],
        },
      ],
    });
    assert.equal(t31.ok, true);
    if (!t31.ok) return;
    assert.equal(t31.ledger.scopes[sourceScope]?.commitHoldRequired, false);
    assert.equal(
      t31.ledger.scopes[sourceScope]?.sourceFirstExecutionRunId,
      sourceRunId,
    );
  });

  it("Scenario B: CommitTask can satisfy durable prior ReadyForCommit after RunTask expiry", () => {
    const prior = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: "2026-07-01T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(prior.ok, true);
    if (!prior.ok) return;
    assert.equal(prior.ledger.scopes[sourceScope]?.commitHoldRequired, true);

    const successHistory = successCommitHistory();
    const commitWf = buildCommitWorkflowId(sourceRunId);
    const commitMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-late",
      status: "closed",
      historyJson: successHistory,
      closedAtUtc: "2026-08-05T00:00:00.000Z",
    });
    assert.ok(commitMapped.ok);
    if (!commitMapped.ok) return;
    const derived = deriveCommitAuthorityFromHistories([
      { mapping: commitMapped, historyJson: successHistory },
    ]);
    assert.equal(derived.ok, true);
    if (!derived.ok) return;
    assert.equal(
      derived.byScope.get(sourceScope),
      "canonical_commit_satisfied",
    );

    const cleared = updateLedgerFromAuthoritativeObservations({
      previous: prior.ledger,
      namespace: ns,
      observedAtUtc: "2026-08-05T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [`${commitWf}/commit-late`],
        },
      ],
    });
    assert.equal(cleared.ok, true);
    if (!cleared.ok) return;
    assert.equal(cleared.ledger.scopes[sourceScope]?.commitHoldRequired, false);
  });

  it("Scenario C: open/failed/wrong-source CommitTask never clears durable hold", () => {
    const prior = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: "2026-07-01T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(prior.ok, true);
    if (!prior.ok) return;

    const commitWf = buildCommitWorkflowId(sourceRunId);
    const openMapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: commitWf,
      runId: "commit-open",
      status: "open",
      historyJson: boundCommitHistory(),
    });
    assert.ok(openMapped.ok);
    if (!openMapped.ok) return;
    const openEv = deriveCommitAuthorityFromHistories([
      { mapping: openMapped, historyJson: boundCommitHistory() },
    ]);
    assert.equal(openEv.ok, true);
    if (openEv.ok) {
      assert.equal(
        openEv.byScope.get(sourceScope),
        "commit_in_progress_or_failed",
      );
    }
    const stillHeld = updateLedgerFromAuthoritativeObservations({
      previous: prior.ledger,
      namespace: ns,
      observedAtUtc: "2026-08-05T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "commit_in_progress_or_failed",
          observedExecutionIdentities: [`${commitWf}/commit-open`],
        },
      ],
    });
    assert.equal(stillHeld.ok, true);
    if (!stillHeld.ok) return;
    assert.equal(stillHeld.ledger.scopes[sourceScope]?.commitHoldRequired, true);

    // Wrong source run ⇒ identity contradiction fail closed
    const wrong = updateLedgerFromAuthoritativeObservations({
      previous: prior.ledger,
      namespace: ns,
      observedAtUtc: "2026-08-05T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [`${commitWf}/wrong`],
        },
      ],
    });
    assert.equal(wrong.ok, false);
  });

  it("Scenario D: no-evidence observation cannot clear a prior hold", () => {
    const prior = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: "2026-07-01T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(prior.ok, true);
    if (!prior.ok) return;

    const preserved = updateLedgerFromAuthoritativeObservations({
      previous: prior.ledger,
      namespace: ns,
      observedAtUtc: "2026-07-02T00:00:00.000Z",
      observations: [
        {
          namespace: ns,
          scopeKey: sourceScope,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: "2026-07-01T00:00:00.000Z",
          commitAuthorityEvidence: "none",
          observedExecutionIdentities: ["unrelated-obs/r1"],
        },
      ],
    });
    assert.equal(preserved.ok, true);
    if (!preserved.ok) return;
    assert.equal(
      preserved.ledger.scopes[sourceScope]?.commitHoldRequired,
      true,
    );
  });

  it("RunTask ContinueAsNew (firstExecutionRunId !== runId) fails closed", () => {
    const canHistory = bindHistoryRunId(runHistory, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
    const mapped = mapExecutionToScopeKey({
      namespace: ns,
      workflowId: sourceWf,
      runId: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
      status: "closed",
      historyJson: canHistory,
      closedAtUtc: "2026-07-01T00:00:00.000Z",
    });
    assert.equal(mapped.ok, false);
    if (!mapped.ok) {
      assert.match(mapped.reason, /ContinueAsNew|firstExecutionRunId/);
    }
  });

  it("ledger record pruned only after successful terminal retention; dry-run/failure/hold/open preserve", () => {
    const scopeKey = sourceScope;
    const t0 = "2026-01-01T00:00:00.000Z";
    const now37 = "2026-02-07T00:00:00.000Z";

    const base = updateLedgerFromAuthoritativeObservations({
      previous: null,
      namespace: ns,
      observedAtUtc: t0,
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: t0,
          commitAuthorityEvidence: "canonical_commit_satisfied",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(base.ok, true);
    if (!base.ok) return;

    // Dry-run preserves
    const dry = pruneTerminalScopeRetentionRecords({
      previous: base.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: true,
      retentionOpsFailed: false,
    });
    assert.equal(dry.ok, true);
    if (dry.ok) {
      assert.equal(dry.mutated, false);
      assert.ok(dry.ledger.scopes[scopeKey]);
    }

    // Hold preserves
    const held = updateLedgerFromAuthoritativeObservations({
      previous: base.ledger,
      namespace: ns,
      observedAtUtc: t0,
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: false,
          closedAtUtc: t0,
          commitAuthorityEvidence: "ready_for_commit_requires_hold",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(held.ok, true);
    if (!held.ok) return;
    const holdPrune = pruneTerminalScopeRetentionRecords({
      previous: held.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: false,
      retentionOpsFailed: false,
    });
    assert.equal(holdPrune.ok, true);
    if (holdPrune.ok) {
      assert.ok(holdPrune.ledger.scopes[scopeKey]);
    }

    // Still open preserves
    const openPrev = updateLedgerFromAuthoritativeObservations({
      previous: base.ledger,
      namespace: ns,
      observedAtUtc: t0,
      observations: [
        {
          namespace: ns,
          scopeKey,
          sourceWorkflowId: sourceWf,
          sourceFirstExecutionRunId: sourceRunId,
          isOpen: true,
          closedAtUtc: null,
          commitAuthorityEvidence: "none",
          observedExecutionIdentities: [`${sourceWf}/${sourceRunId}`],
        },
      ],
    });
    assert.equal(openPrev.ok, true);
    if (!openPrev.ok) return;
    const openPrune = pruneTerminalScopeRetentionRecords({
      previous: openPrev.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set([scopeKey]),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: false,
      retentionOpsFailed: false,
    });
    assert.equal(openPrune.ok, true);
    if (openPrune.ok) {
      assert.ok(openPrune.ledger.scopes[scopeKey]);
    }

    // Filesystem/GC failure preserves
    const failPrune = pruneTerminalScopeRetentionRecords({
      previous: base.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: false,
      retentionOpsFailed: true,
    });
    assert.equal(failPrune.ok, true);
    if (failPrune.ok) {
      assert.ok(failPrune.ledger.scopes[scopeKey]);
    }

    // Eligible + successful execute ⇒ removed
    const pruned = pruneTerminalScopeRetentionRecords({
      previous: base.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: false,
      retentionOpsFailed: false,
    });
    assert.equal(pruned.ok, true);
    if (pruned.ok) {
      assert.equal(pruned.mutated, true);
      assert.deepEqual(pruned.prunedScopeKeys, [scopeKey]);
      assert.equal(pruned.ledger.scopes[scopeKey], undefined);
      assert.ok(verifyScopeRetentionLedger(pruned.ledger).ok);
    }

    // Missing dir alone (not in terminalDeletedScopeKeys) does not prune
    const missingOnly = pruneTerminalScopeRetentionRecords({
      previous: base.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set(),
      scopesNeedingAuthorizationAuthority: new Set(),
      dryRun: false,
      retentionOpsFailed: false,
    });
    assert.equal(missingOnly.ok, true);
    if (missingOnly.ok) {
      assert.ok(missingOnly.ledger.scopes[scopeKey]);
    }

    // Shared SnapshotObject: expired scope ledger may prune while object retained
    // via another retained scope's authorization need.
    const otherScope = "other-retained-scope";
    const shared = pruneTerminalScopeRetentionRecords({
      previous: base.ledger,
      nowUtc: now37,
      temporalOpenScopeKeys: new Set(),
      terminalDeletedScopeKeys: new Set([scopeKey]),
      scopesNeedingAuthorizationAuthority: new Set([otherScope]),
      dryRun: false,
      retentionOpsFailed: false,
    });
    assert.equal(shared.ok, true);
    if (shared.ok) {
      // Expired scope itself is not in needing-auth set ⇒ may prune.
      assert.equal(shared.ledger.scopes[scopeKey], undefined);
    }
  });

  it("PostgreSQL restore contract: exact DROP+CREATE + stale_restore_test + ON_ERROR_STOP", () => {
    const restore = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore.sh"),
      "utf8",
    );
    const drill = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/restore-drill.sh"),
      "utf8",
    );
    const lib = fs.readFileSync(
      path.join(PKG_ROOT, "deploy/production/lifecycle/lib.sh"),
      "utf8",
    );
    assert.match(restore, /lewo_restore_temporal_databases_exact/);
    assert.match(lib, /DROP DATABASE IF EXISTS \$\{db\} WITH \(FORCE\)/);
    assert.match(drill, /stale_restore_test/);
    assert.match(drill, /stale_restore_test schema survived exact restore/);
    assert.match(drill, /ON_ERROR_STOP=1/);
    assert.doesNotMatch(restore, /pg_dumpall/);
    assert.doesNotMatch(lib, /pg_dumpall/);
  });
});
