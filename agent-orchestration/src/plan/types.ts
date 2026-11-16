/**
 * Trusted plan authority types (TA015 / capability 003).
 * Compact Temporal-oriented manifest — no planId, no full task bodies.
 */

import type {
  TaskDefinitionDigest,
  TaskPlanDigest,
} from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type { OrdinaryChecksVerificationAuthority } from "./verification-authority.js";

/**
 * Compact task row inside {@link TrustedPlanSnapshot}.
 * Full human-readable definition remains at the bound Git revision.
 */
export interface TrustedPlanTask {
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
  /** Dependency taskKeys that must be trusted-completed first; empty = free. */
  readonly dependsOn: readonly string[];
  /** Stable document order (0-based) when dependencies are equal/absent. */
  readonly ordinal: number;
  /**
   * Frozen source-plan phase identity (`phase-{n}`). Required on TA028-native
   * snapshots; absent only on pre-TA028 replay/legacy compact rows. Mixed
   * presence is forbidden.
   */
  readonly phaseKey?: string;
}

/**
 * Immutable campaign plan authority. Identity is planDigest + Git binding.
 * No authoritative planId / registry.
 */
export interface TrustedPlanSnapshot {
  readonly planDigest: TaskPlanDigest;
  readonly sourceRepositoryKey: string;
  /** Exact full Git commit id that freezes plan/task definitions. */
  readonly planSourceRevision: TreeRevision;
  /** Repo-relative logical locator of the Speckit plan file. */
  readonly sourcePlanLocator: string;
  readonly tasks: readonly TrustedPlanTask[];
  /**
   * Frozen verification authority. Absent on legacy campaigns, which keep the
   * previous admission and path-gate behavior. Present only when the campaign
   * opted into ordinary-checks authority at bind time.
   */
  readonly verificationAuthority?: OrdinaryChecksVerificationAuthority;
}

/**
 * Operator bind request. Caller selects repositoryKey + locator + exact
 * trusted source revision. Working-tree tip is never implicit authority.
 */
export interface BindTrustedPlanRequest {
  readonly repositoryKey: string;
  /** Exact full Git commit (40 or 64 lowercase hex). */
  readonly planSourceRevision: string;
  /** Repository-relative Speckit plan locator (e.g. tasks.md path). */
  readonly sourcePlanLocator: string;
  /**
   * Opt-in verification authority for a new campaign. Omit to bind the legacy
   * authority used by campaigns that already froze a plan snapshot.
   */
  readonly verificationAuthority?: OrdinaryChecksVerificationAuthority;
}

/**
 * Canonical Speckit task definition produced by versioned canonicalization.
 * Checkbox state is intentionally absent (non-authoritative metadata).
 */
export interface CanonicalTaskDefinitionV1 {
  readonly schemaVersion: "task-definition/speckit-v1";
  readonly taskKey: string;
  /** Original Speckit id (e.g. T097) before taskKey mapping. */
  readonly sourceTaskId: string;
  readonly parallelizable: boolean;
  /** Story marker without brackets, e.g. "US1"; null when absent. */
  readonly story: string | null;
  /** Human-readable instruction text after id/markers (includes refs/depends prose). */
  readonly instruction: string;
  /** Mapped dependency taskKeys in source declaration order. */
  readonly dependsOn: readonly string[];
}

/** Exact definition returned only after digest equality proof. */
export interface ResolvedTrustedTaskDefinition {
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
  readonly canonical: CanonicalTaskDefinitionV1;
  readonly canonicalUtf8: string;
}

/**
 * Pure eligibility completion hint for TA015 tests / future TA016.
 * Not a durable TrustedTaskCompletion record.
 */
export interface PlanEligibilityCompletion {
  readonly taskKey: string;
  readonly definitionDigest: TaskDefinitionDigest;
}

export type EligibleTaskSelection =
  | { readonly kind: "eligible"; readonly task: TrustedPlanTask }
  | { readonly kind: "none_eligible" };
