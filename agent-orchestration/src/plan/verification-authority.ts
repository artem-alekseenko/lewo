/**
 * Campaign-frozen verification authority.
 *
 * Absence is the legacy authority: no plan-wide declared-check admission and
 * no path-selected ordinary web or orchestrator unit gates. New campaigns opt
 * in by binding {@link ORDINARY_CHECKS_VERIFICATION_AUTHORITY} into the
 * trusted plan snapshot. Existing snapshots omit the field, so their digest
 * and gate behavior stay on the previous authority.
 */

export const ORDINARY_CHECKS_VERIFICATION_AUTHORITY =
  "verification-authority/ordinary-checks-v1" as const;

/**
 * Compact plan digest schema used only when a snapshot freezes the
 * ordinary-checks authority. Legacy snapshots stay on task-plan/v1 or v2.
 */
export const TASK_PLAN_SCHEMA_VERSION_V3 = "task-plan/v3" as const;

export type OrdinaryChecksVerificationAuthority =
  typeof ORDINARY_CHECKS_VERIFICATION_AUTHORITY;

export function isOrdinaryChecksVerificationAuthority(
  authority: string | undefined,
): authority is OrdinaryChecksVerificationAuthority {
  return authority === ORDINARY_CHECKS_VERIFICATION_AUTHORITY;
}

/**
 * Child and activity payloads omit the key when the campaign did not opt in.
 * An unknown id fails closed instead of falling through to legacy behavior.
 */
export function verificationAuthorityFields(
  authority: string | undefined,
):
  | { readonly verificationAuthority: OrdinaryChecksVerificationAuthority }
  | Record<string, never> {
  if (authority === undefined) {
    return {};
  }
  if (!isOrdinaryChecksVerificationAuthority(authority)) {
    throw new Error("unsupported verification authority");
  }
  return { verificationAuthority: authority };
}
