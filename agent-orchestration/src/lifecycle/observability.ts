/**
 * Operational observability contracts (TA013.3).
 * No secrets / correlation IDs / raw artifacts as Prometheus labels.
 */

import { PRODUCTION_RPO_HOURS } from "./recovery-model.js";

export const WORKER_ROLES_FOR_METRICS = [
  "orchestration",
  "workspace",
  "executor",
  "validation",
  "report-validator",
  "reviewer",
  "commit",
] as const;

export type WorkerRoleMetric = (typeof WORKER_ROLES_FOR_METRICS)[number];

/** Metric names (Prometheus textfile / exposition). */
export const METRIC_NAMES = {
  backupLastSuccessUnixtime: "lewo_backup_last_success_timestamp_seconds",
  backupAgeSeconds: "lewo_backup_age_seconds",
  backupFailure: "lewo_backup_failure",
  restoreDrillLastSuccessUnixtime:
    "lewo_restore_drill_last_success_timestamp_seconds",
  retentionSuccess: "lewo_retention_success",
  retentionFailure: "lewo_retention_failure",
  retentionFailClosed: "lewo_retention_fail_closed",
  retentionCandidates: "lewo_retention_candidates",
  retentionDeletions: "lewo_retention_deletions",
  replayGateSuccess: "lewo_replay_gate_success",
  replayGateFailure: "lewo_replay_gate_failure",
  replayGateLastSuccessUnixtime:
    "lewo_replay_gate_last_success_timestamp_seconds",
  replayGateLastFailureUnixtime:
    "lewo_replay_gate_last_failure_timestamp_seconds",
  deployGateResult: "lewo_deploy_gate_result",
  deployOperationalState: "lewo_deploy_operational_state",
  cleanupFailure: "lewo_cleanup_failure",
  diskFreeBytes: "lewo_disk_free_bytes",
  temporalReady: "lewo_temporal_ready",
  workerAvailable: "lewo_worker_available",
  systemdUnitFailed: "lewo_systemd_unit_failed",
  /** @deprecated Prefer last_success_timestamp + age; kept for migration notes. */
  deadmanHeartbeatSuccess: "lewo_deadman_heartbeat_success",
  deadmanLastSuccessUnixtime: "lewo_deadman_last_success_timestamp_seconds",
  deadmanHeartbeatAgeSeconds: "lewo_deadman_heartbeat_age_seconds",
} as const;

/** Default freshness window for Worker poller evidence files (seconds). */
export const POLLER_EVIDENCE_MAX_AGE_SECONDS = 120;

/**
 * Poller evidence is fresh only when present, positive, and within max age.
 * Stale poller-role=1 must not keep a Worker healthy forever.
 *
 * Preferred production model: poller-probe queries Temporal synchronously on
 * every metrics collection. Durable positive evidence from a prior Worker
 * generation / prior host boot must not authorize current availability.
 */
export function pollerEvidenceFresh(input: {
  present: boolean;
  value: 0 | 1 | null;
  observedAtUnixSeconds: number | null;
  nowUnixSeconds: number;
  maxAgeSeconds?: number;
  /** Worker process start / unit ActiveEnterTimestamp — evidence older is stale. */
  workerStartedAtUnixSeconds?: number | null;
  /** Current host boot_id; evidence from a prior boot is immediately invalid. */
  currentBootId?: string | null;
  /** bootId recorded with the evidence observation. */
  evidenceBootId?: string | null;
  /** Current Worker unit invocation/start generation marker. */
  currentWorkerGeneration?: string | null;
  /** Generation recorded with the evidence observation. */
  evidenceWorkerGeneration?: string | null;
}): boolean {
  if (!input.present || input.value !== 1) return false;
  if (
    input.observedAtUnixSeconds === null ||
    !Number.isFinite(input.observedAtUnixSeconds)
  ) {
    return false;
  }
  const maxAge = input.maxAgeSeconds ?? POLLER_EVIDENCE_MAX_AGE_SECONDS;
  if (input.nowUnixSeconds - input.observedAtUnixSeconds > maxAge) {
    return false;
  }
  if (
    input.workerStartedAtUnixSeconds != null &&
    Number.isFinite(input.workerStartedAtUnixSeconds) &&
    input.observedAtUnixSeconds < input.workerStartedAtUnixSeconds
  ) {
    return false;
  }
  if (
    input.currentBootId != null &&
    input.currentBootId !== "" &&
    input.evidenceBootId != null &&
    input.evidenceBootId !== input.currentBootId
  ) {
    return false;
  }
  if (
    input.currentWorkerGeneration != null &&
    input.currentWorkerGeneration !== "" &&
    input.evidenceWorkerGeneration != null &&
    input.evidenceWorkerGeneration !== input.currentWorkerGeneration
  ) {
    return false;
  }
  return true;
}

export function deadmanHeartbeatMetrics(input: {
  lastSuccessUnixSeconds: number | null;
  nowUnixSeconds: number;
}): {
  lastSuccessTimestampSeconds: number;
  ageSeconds: number;
  /** Derived freshness boolean for local observers (not host-loss). */
  successFresh: 0 | 1;
} {
  if (
    input.lastSuccessUnixSeconds === null ||
    !Number.isFinite(input.lastSuccessUnixSeconds) ||
    input.lastSuccessUnixSeconds <= 0
  ) {
    return {
      lastSuccessTimestampSeconds: 0,
      ageSeconds: Number.MAX_SAFE_INTEGER,
      successFresh: 0,
    };
  }
  const age = Math.max(0, input.nowUnixSeconds - input.lastSuccessUnixSeconds);
  return {
    lastSuccessTimestampSeconds: input.lastSuccessUnixSeconds,
    ageSeconds: age,
    successFresh: age <= 120 ? 1 : 0,
  };
}

export const DISK_WARNING_RATIO = 0.15;
export const DISK_CRITICAL_RATIO = 0.05;

export type DiskPressure = "ok" | "warning" | "critical";

export function classifyDiskPressure(input: {
  freeBytes: number;
  totalBytes: number;
}): DiskPressure {
  if (
    !Number.isFinite(input.freeBytes) ||
    !Number.isFinite(input.totalBytes) ||
    input.totalBytes <= 0
  ) {
    return "critical";
  }
  const ratio = input.freeBytes / input.totalBytes;
  if (ratio <= DISK_CRITICAL_RATIO) return "critical";
  if (ratio <= DISK_WARNING_RATIO) return "warning";
  return "ok";
}

export function backupAgeAlert(ageHours: number): boolean {
  return !Number.isFinite(ageHours) || ageHours > PRODUCTION_RPO_HOURS;
}

const FORBIDDEN_LABEL_KEYS =
  /correlation|workflow[_-]?id|run[_-]?id|prompt|secret|password|token|artifact/i;

export function assertSafeMetricLabels(
  labels: Record<string, string>,
): void {
  for (const [k, v] of Object.entries(labels)) {
    if (FORBIDDEN_LABEL_KEYS.test(k) || FORBIDDEN_LABEL_KEYS.test(v)) {
      throw new Error(`forbidden high-cardinality/secret metric label ${k}`);
    }
    if (v.length > 64) {
      throw new Error(`metric label value too long for ${k}`);
    }
  }
}

export function formatPrometheusText(
  samples: readonly {
    name: string;
    value: number;
    labels?: Record<string, string>;
  }[],
): string {
  const lines: string[] = [];
  for (const s of samples) {
    if (s.labels) assertSafeMetricLabels(s.labels);
    const labelStr = s.labels
      ? `{${Object.entries(s.labels)
          .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
          .map(([k, v]) => `${k}="${v.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`)
          .join(",")}}`
      : "";
    lines.push(`${s.name}${labelStr} ${s.value}`);
  }
  return `${lines.join("\n")}\n`;
}

export interface AlertDefinition {
  readonly id: string;
  readonly summary: string;
  readonly expr: string;
  /** Host-local monitor cannot detect total VPS loss. */
  readonly requiresOffHostObserver: boolean;
}

export const ALERT_DEFINITIONS: readonly AlertDefinition[] = [
  {
    id: "temporal_unavailable",
    summary: "Temporal readiness probe failed",
    expr: "lewo_temporal_ready == 0",
    requiresOffHostObserver: false,
  },
  {
    id: "worker_unavailable",
    summary: "Required Worker unavailable or poller missing",
    expr: "lewo_worker_available == 0",
    requiresOffHostObserver: false,
  },
  {
    id: "backup_failed",
    summary: "Backup job failed",
    expr: "lewo_backup_failure == 1",
    requiresOffHostObserver: false,
  },
  {
    id: "backup_older_than_rpo",
    summary: `Backup age exceeds RPO (${PRODUCTION_RPO_HOURS}h)`,
    expr: "lewo_backup_age_seconds > 86400",
    requiresOffHostObserver: false,
  },
  {
    id: "restore_drill_stale",
    summary: "Restore drill older than monthly cadence",
    expr: "(time() - lewo_restore_drill_last_success_timestamp_seconds) > 2592000",
    requiresOffHostObserver: false,
  },
  {
    id: "retention_failure",
    summary: "Retention/cleanup failure",
    expr: "lewo_retention_failure == 1",
    requiresOffHostObserver: false,
  },
  {
    id: "disk_warning",
    summary: "Disk free below warning threshold",
    expr: `lewo_disk_free_ratio <= ${DISK_WARNING_RATIO}`,
    requiresOffHostObserver: false,
  },
  {
    id: "disk_critical",
    summary: "Disk free below critical threshold",
    expr: `lewo_disk_free_ratio <= ${DISK_CRITICAL_RATIO}`,
    requiresOffHostObserver: false,
  },
  {
    id: "replay_deploy_gate_failure",
    summary: "Replay or deployment gate failure",
    expr: "lewo_replay_gate_failure == 1",
    requiresOffHostObserver: false,
  },
  {
    id: "host_loss_deadman",
    summary:
      "Off-host dead-man/heartbeat missing — host-loss alerting requires external observer",
    expr: "lewo_deadman_heartbeat_age_seconds > 120 or lewo_deadman_last_success_timestamp_seconds == 0",
    requiresOffHostObserver: true,
  },
] as const;

export function deadmanConfigFailClosed(input: {
  liveAlertingEnabled: boolean;
  endpointConfigured: boolean;
  credentialsPathConfigured: boolean;
}): { ok: true } | { ok: false; reason: string } {
  if (!input.liveAlertingEnabled) {
    return { ok: true };
  }
  if (!input.endpointConfigured) {
    return {
      ok: false,
      reason: "live alerting enabled but dead-man HTTPS endpoint missing",
    };
  }
  if (!input.credentialsPathConfigured) {
    return {
      ok: false,
      reason:
        "live alerting enabled but dead-man credentials file path missing (no env/argv secrets)",
    };
  }
  return { ok: true };
}

export type DeployOperationalState =
  | "idle"
  | "gating"
  | "switching"
  | "post_switch_verify"
  | "success"
  | "failed_pre_switch"
  | "failed_post_switch";

export function deployOperationalStateCode(
  state: DeployOperationalState,
): number {
  switch (state) {
    case "idle":
      return 0;
    case "gating":
      return 1;
    case "switching":
      return 2;
    case "post_switch_verify":
      return 3;
    case "success":
      return 4;
    case "failed_pre_switch":
      return 5;
    case "failed_post_switch":
      return 6;
    default:
      return -1;
  }
}

/**
 * Worker availability must reflect fresh poller presence, not merely systemd active.
 */
export function workerAvailability(input: {
  systemdActive: boolean;
  pollerPresent: boolean | null;
  /** When provided, overrides pollerPresent with freshness semantics. */
  pollerFresh?: boolean;
}): 0 | 1 {
  if (!input.systemdActive) return 0;
  if (input.pollerFresh !== undefined) {
    return input.pollerFresh ? 1 : 0;
  }
  if (input.pollerPresent === null) return 0; // unknown poller => unavailable
  return input.pollerPresent ? 1 : 0;
}

export interface BackupAttemptRecord {
  readonly startedAtUtc: string;
  readonly finishedAtUtc: string;
  readonly result: "success" | "failure";
  readonly code: string;
  readonly reason: string;
}

/**
 * Failed backup after prior success must raise failure while preserving the
 * older successful recovery-point timestamp.
 */
export function backupFailureGauge(input: {
  lastAttempt: BackupAttemptRecord | null;
  lastSuccessTimestampPresent: boolean;
}): number {
  if (!input.lastAttempt) {
    return input.lastSuccessTimestampPresent ? 0 : 1;
  }
  return input.lastAttempt.result === "failure" ? 1 : 0;
}

export interface RetentionMetrics {
  readonly success: 0 | 1;
  readonly failure: 0 | 1;
  readonly failClosed: 0 | 1;
  readonly candidates: number;
  readonly deletions: number;
}

/**
 * Missing/ambiguous Temporal protection authority is NOT retention_success=1.
 */
export function retentionMetricsFromReport(input: {
  authoritative: boolean;
  failClosed: boolean;
  mutationError: boolean;
  candidates: number;
  deletions: number;
}): RetentionMetrics {
  if (!input.authoritative || input.failClosed) {
    return {
      success: 0,
      failure: input.mutationError ? 1 : 0,
      failClosed: 1,
      candidates: input.candidates,
      deletions: 0,
    };
  }
  if (input.mutationError) {
    return {
      success: 0,
      failure: 1,
      failClosed: 0,
      candidates: input.candidates,
      deletions: input.deletions,
    };
  }
  return {
    success: 1,
    failure: 0,
    failClosed: 0,
    candidates: input.candidates,
    deletions: input.deletions,
  };
}
