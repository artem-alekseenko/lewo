/**
 * Deterministic compact TrustedPlanSnapshot bounds (TA015).
 *
 * Rationale (2026-08):
 * - Product Speckit plan `001` currently has 332 tasks / max 27 depends /
 *   ~147 KiB source Markdown / longest task line ~1.9 KiB.
 * - Compact manifest excludes full task bodies (remain in Git).
 * - Temporal Event History must stay small (FR-ORCH-019); typical gRPC
 *   payload ceilings are multi-MiB — 256 KiB keeps campaign input compact
 *   with headroom for Continue-As-New checkpoints.
 * - Fail closed on exceed; never truncate.
 */

import { KEY_MAX_LENGTH } from "../pure/keys.js";

/** Maximum tasks in one bound plan (001 has 332). */
export const PLAN_MAX_TASK_COUNT = 512;

/** Maximum `dependsOn` entries per task (001 max observed 27). */
export const PLAN_MAX_DEPENDS_PER_TASK = 64;

/** Maximum repo-relative `sourcePlanLocator` UTF-8 byte length. */
export const PLAN_MAX_LOCATOR_BYTES = 512;

/** Maximum Speckit plan-file UTF-8 bytes read from Git. */
export const PLAN_MAX_SOURCE_FILE_BYTES = 2 * 1024 * 1024;

/**
 * Maximum UTF-8 bytes of the canonical compact-manifest serialization
 * (planDigest preimage). Full task bodies are excluded.
 */
export const PLAN_MAX_COMPACT_MANIFEST_BYTES = 256 * 1024;

/**
 * Maximum single-task instruction UTF-8 bytes after parse.
 * Counts the complete captured instruction string, including the required
 * `(depends: …)` marker text (not a stripped prose-only body).
 */
export const PLAN_MAX_INSTRUCTION_BYTES = 8 * 1024;

/** Re-export existing orchestration taskKey length bound. */
export const PLAN_MAX_TASK_KEY_LENGTH = KEY_MAX_LENGTH;

/** Maximum source-plan phase number encoded as `phase-{n}`. */
export const PLAN_MAX_PHASE_NUMBER = 9999;

/** phaseKey uses the same KEY_PATTERN length cap as taskKey. */
export const PLAN_MAX_PHASE_KEY_LENGTH = KEY_MAX_LENGTH;

export const PLAN_BOUNDS = {
  maxTaskCount: PLAN_MAX_TASK_COUNT,
  maxDependsPerTask: PLAN_MAX_DEPENDS_PER_TASK,
  maxLocatorBytes: PLAN_MAX_LOCATOR_BYTES,
  maxSourceFileBytes: PLAN_MAX_SOURCE_FILE_BYTES,
  maxCompactManifestBytes: PLAN_MAX_COMPACT_MANIFEST_BYTES,
  maxInstructionBytes: PLAN_MAX_INSTRUCTION_BYTES,
  maxTaskKeyLength: PLAN_MAX_TASK_KEY_LENGTH,
  maxPhaseNumber: PLAN_MAX_PHASE_NUMBER,
  maxPhaseKeyLength: PLAN_MAX_PHASE_KEY_LENGTH,
} as const;
