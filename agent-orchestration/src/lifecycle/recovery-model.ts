/**
 * TA013.3 production recovery model and explicit SLO (single-VPS, NON-HA).
 *
 * Backup is restore durability under host loss — not HA/failover.
 */

/** Production baseline recovery point objective (hours). */
export const PRODUCTION_RPO_HOURS = 24;

/** Production baseline recovery time objective (hours). */
export const PRODUCTION_RTO_HOURS = 4;

/** Encrypted off-host backup cadence (hours). */
export const BACKUP_CADENCE_HOURS = 24;

/** Restore drill cadence (days). */
export const RESTORE_DRILL_CADENCE_DAYS = 30;

/** Temporal namespace history retention baseline (days). */
export const TEMPORAL_NAMESPACE_RETENTION_DAYS = 30;

/**
 * Local run-state retention after closed Workflow:
 * Temporal retention + 7-day safety grace.
 */
export const LOCAL_CLOSED_SCOPE_RETENTION_DAYS =
  TEMPORAL_NAMESPACE_RETENTION_DAYS + 7;

export const BACKUP_MANIFEST_SCHEMA_VERSION = "lewo-backup-manifest/v1";

export const DEPLOY_GATE_ATTESTATION_SCHEMA_VERSION =
  "lewo-deploy-gate-attestation/v1";

export type RecoveryFailureClass =
  | "process_worker_failure"
  | "temporal_service_restart"
  | "host_loss"
  | "corrupted_local_durable_state"
  | "failed_application_deployment"
  | "failed_temporal_schema_upgrade";

export interface RecoveryClassDescription {
  readonly class: RecoveryFailureClass;
  readonly recoveryPath: string;
  readonly requiresRestore: boolean;
  readonly notes: string;
}

/**
 * Explicit distinction of failure classes. Backup is never described as
 * HA/failover.
 */
export const RECOVERY_FAILURE_CLASSES: readonly RecoveryClassDescription[] = [
  {
    class: "process_worker_failure",
    recoveryPath: "Temporal Event History replay after Worker/process restart",
    requiresRestore: false,
    notes:
      "Normal Temporal recovery. systemd restarts Workers; Activities may re-run (at-least-once).",
  },
  {
    class: "temporal_service_restart",
    recoveryPath:
      "systemd/Compose restart of Temporal + Workers; history remains on dedicated Temporal PostgreSQL",
    requiresRestore: false,
    notes:
      "Single-VPS process restart, not host failover. Persistence must still be intact on host.",
  },
  {
    class: "host_loss",
    recoveryPath:
      "Encrypted off-host backup restore onto replacement host (RPO/RTO apply)",
    requiresRestore: true,
    notes:
      "Complete VPS loss stops Temporal and Workers simultaneously. No automatic host failover.",
  },
  {
    class: "corrupted_local_durable_state",
    recoveryPath:
      "Stop services; restore from last successful off-host backup; re-apply Ansible ownership/ACLs/secrets",
    requiresRestore: true,
    notes:
      "Local durable capability roots / Git / Temporal DB corruption is a restore case, not Worker restart.",
  },
  {
    class: "failed_application_deployment",
    recoveryPath:
      "Leave current symlink unchanged on pre-switch failure; explicit replay-gated rollback on post-switch failure",
    requiresRestore: false,
    notes:
      "Immutable releases under releases/<sha>. Fix-forward if prior release cannot replay current histories.",
  },
  {
    class: "failed_temporal_schema_upgrade",
    recoveryPath:
      "Stop progression; no automatic schema downgrade; restore Temporal DB from pre-upgrade backup when binary rollback is incompatible",
    requiresRestore: true,
    notes:
      "Schema restore reverts Temporal persistence to the backup RPO point. PostgreSQL major upgrades are out of band.",
  },
] as const;

export function rpoBreached(backupAgeHours: number): boolean {
  if (!Number.isFinite(backupAgeHours) || backupAgeHours < 0) {
    return true;
  }
  return backupAgeHours > PRODUCTION_RPO_HOURS;
}

export function restoreDrillStale(daysSinceLastDrill: number): boolean {
  if (!Number.isFinite(daysSinceLastDrill) || daysSinceLastDrill < 0) {
    return true;
  }
  return daysSinceLastDrill > RESTORE_DRILL_CADENCE_DAYS;
}
