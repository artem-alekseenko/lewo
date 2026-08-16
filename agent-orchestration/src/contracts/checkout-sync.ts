/**
 * Post-commit checked-out target synchronization outcomes (TA025).
 *
 * Distinct from CommitFailureCode: a successful target-ref CAS may still
 * yield a failed checkout synchronization. The committed revision remains
 * authoritative; campaign advancement must pause until coherence is proven.
 */

/** Closed set — never parse free-form git status text into these codes. */
export type CheckoutSynchronizationFailureCode =
  | "checkout_dirty"
  | "checkout_ambiguous"
  | "checkout_unavailable"
  | "checkout_containment_unsafe"
  | "checkout_concurrent_modification"
  | "checkout_unexpected_state"
  | "checkout_target_ref_mismatch"
  | "checkout_configuration_mismatch"
  | "checkout_sync_technical";

export const CHECKOUT_SYNCHRONIZATION_FAILURE_CODES: readonly CheckoutSynchronizationFailureCode[] =
  [
    "checkout_dirty",
    "checkout_ambiguous",
    "checkout_unavailable",
    "checkout_containment_unsafe",
    "checkout_concurrent_modification",
    "checkout_unexpected_state",
    "checkout_target_ref_mismatch",
    "checkout_configuration_mismatch",
    "checkout_sync_technical",
  ] as const;

/**
 * Bounded post-commit checkout synchronization outcome.
 *
 * - `not_required` — target ref is not checked out in any worktree, AND
 *   configured `targetRef` still points at the committed revision
 * - `synchronized` — checked-out worktree index/worktree match the new commit,
 *   AND configured `targetRef` points at that revision
 * - `failed` — commit/ref retained; safe sync / target-ref proof could not
 *   be established (including target-ref drift or absence)
 */
export type CheckoutSynchronizationOutcome =
  | { readonly status: "not_required" }
  | { readonly status: "synchronized" }
  | {
      readonly status: "failed";
      readonly failureCode: CheckoutSynchronizationFailureCode;
    };

/** Resume-time coherence proof (does not mutate refs or create commits). */
export type CheckoutCoherenceProofResult =
  | { readonly coherent: true; readonly status: "not_required" | "synchronized" }
  | {
      readonly coherent: false;
      readonly failureCode: CheckoutSynchronizationFailureCode;
    };

/**
 * Structured target-ref observation (never worktree contents as authority).
 *
 * - `present` — exact fully-qualified ref resolves to a commit OID
 * - `absent` — ref missing / unreadable as a verified ref
 * - `technical_failure` — Git invocation / OID validation failure
 */
export type TargetRefReadResult =
  | { readonly status: "present"; readonly commitOid: string }
  | { readonly status: "absent" }
  | { readonly status: "technical_failure" };

export interface ProveCheckedOutTargetCoherentInput {
  /**
   * Semantic repository identity from DevelopmentRun plan authority
   * (`working.plan.sourceRepositoryKey`). Must match Commit Worker
   * `config.capabilities.repository.repositoryKey`.
   */
  readonly sourceRepositoryKey: string;
  /**
   * Exact `CommittedResult.targetRef` from the successful CommitTask.
   * Must match Commit Worker `config.targetRef`. Never sourced from current
   * Worker config inside the Workflow, and never from resume-signal input.
   */
  readonly targetRef: string;
  /** Exact committed revision (`TrustedTaskCompletion.committedRevision`). */
  readonly expectedCommitRevision: string;
}
