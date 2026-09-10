/**
 * Account-switch cleanup (T227).
 *
 * FR-OFF-004, AC-US4-004, RISK-011, ADR-0007: when online re-resolution returns
 * a different `AccountBindingId` from the open `(AccountBindingId,
 * OnboardingSessionId)` partition, or when the authenticated principal is
 * uncertain, immediately close and hide the prior IndexedDB partition. Do not
 * copy or merge partitions. Do not expose pending values or results to another
 * account. Do not submit a pending mutation until online re-resolution.
 * `AccountBindingId` is an opaque partition alias, not authorization; this
 * module never guesses account equality from a Firebase UID or an old binding.
 *
 * T228 wires this guard into controller phases. This module does not import
 * Vue, a router, or a global state library.
 */

import type { ContractIssue } from "@/shared/contracts/types";
import { parseScreenDocument } from "@/shared/contracts/validate";
import type {
  OfflinePartitionKey,
  OfflinePartitionSnapshot,
  OfflineStore,
  OfflineStoreFailureReason,
} from "../infrastructure/offline_store";
import {
  isOfflinePartitionKey,
  partitionKeysEqual,
} from "../infrastructure/offline_store";

export const ACCOUNT_GUARD_FAILURE_REASONS = [
  "invalid_document",
  "invalid_partition_key",
  "principal_uncertain",
  "online_resolution_required",
] as const;

export type AccountGuardFailureReason =
  | (typeof ACCOUNT_GUARD_FAILURE_REASONS)[number]
  | OfflineStoreFailureReason;

export type AccountGuardFailure = {
  readonly ok: false;
  readonly reason: AccountGuardFailureReason;
  readonly issues?: readonly ContractIssue[];
};

export type AccountGuardAction =
  | "unchanged"
  | "opened"
  | "switched"
  | "closed_hidden";

export type AccountGuardApplied = {
  readonly ok: true;
  readonly action: AccountGuardAction;
  readonly currentKey?: OfflinePartitionKey;
};

export type AccountGuardResult = AccountGuardApplied | AccountGuardFailure;

export type AccountGuardRevealResult =
  | { readonly ok: true; readonly value: OfflinePartitionSnapshot }
  | AccountGuardFailure;

export type AccountGuard = {
  /**
   * Apply a schema-valid online-resolved ScreenDocument. A different binding
   * immediately closes and hides the prior partition. The same binding opens
   * that partition. Pending mutation may be submitted only for the resolved
   * current key.
   */
  applyOnlineResolution(document: unknown): Promise<AccountGuardResult>;
  /**
   * Sign-out, authentication-principal change, or account ambiguity.
   * Immediately close and hide the prior partition. Token-expiry pause for a
   * still-known original account remains T226 reconnect (FR-OFF-006).
   */
  markPrincipalUncertain(): Promise<AccountGuardResult>;
  /**
   * True only when the open partition key matches the last online-resolved
   * binding/session pair and the principal is certain.
   */
  maySubmitPendingMutation(): boolean;
  /**
   * Snapshot of the currently resolved partition. Fails closed when the
   * principal is uncertain, re-resolution is required, or the store handle is
   * not the last resolved key — so a second account never receives pending
   * values from a hidden partition (AC-US4-004).
   */
  revealSnapshot(): Promise<AccountGuardRevealResult>;
};

export type CreateAccountGuardOptions = {
  readonly store: OfflineStore;
};

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function rejected(
  reason: AccountGuardFailureReason,
  extras: Omit<AccountGuardFailure, "ok" | "reason"> = {},
): AccountGuardFailure {
  return { ok: false, reason, ...extras };
}

function partitionKeyFromResolvedDocument(
  document: Record<string, unknown>,
): OfflinePartitionKey | undefined {
  const accountBindingId = document.accountBindingId;
  const onboardingSessionId = document.onboardingSessionId;
  if (!isNonEmptyString(accountBindingId) || !isNonEmptyString(onboardingSessionId)) {
    return undefined;
  }
  const key = { accountBindingId, onboardingSessionId };
  if (!isOfflinePartitionKey(key)) {
    return undefined;
  }
  return key;
}

function copyKey(key: OfflinePartitionKey): OfflinePartitionKey {
  return {
    accountBindingId: key.accountBindingId,
    onboardingSessionId: key.onboardingSessionId,
  };
}

function applied(
  action: AccountGuardAction,
  currentKey: OfflinePartitionKey | undefined,
): AccountGuardApplied {
  if (currentKey === undefined) {
    return { ok: true, action };
  }
  return { ok: true, action, currentKey: copyKey(currentKey) };
}

function bindingsDiffer(
  left: OfflinePartitionKey,
  right: OfflinePartitionKey,
): boolean {
  return left.accountBindingId !== right.accountBindingId;
}

export function createAccountGuard(
  options: CreateAccountGuardOptions,
): AccountGuard {
  const store = options.store;
  let principalCertain = true;
  let lastResolvedKey: OfflinePartitionKey | undefined;

  function resolvedCurrentKey(): OfflinePartitionKey | undefined {
    if (!principalCertain || lastResolvedKey === undefined) {
      return undefined;
    }
    const current = store.currentKey();
    if (current === undefined || !partitionKeysEqual(current, lastResolvedKey)) {
      return undefined;
    }
    return current;
  }

  async function hidePrior(key: OfflinePartitionKey): Promise<AccountGuardResult | undefined> {
    const hidden = await store.hide(key);
    if (!hidden.ok) {
      return hidden;
    }
    return undefined;
  }

  return {
    async applyOnlineResolution(document) {
      const parsed = parseScreenDocument(document);
      if (!parsed.ok) {
        return rejected("invalid_document", { issues: parsed.issues });
      }
      const resolvedKey = partitionKeyFromResolvedDocument(parsed.value);
      if (resolvedKey === undefined) {
        return rejected("invalid_partition_key");
      }

      const openKey = store.currentKey();
      if (openKey !== undefined && bindingsDiffer(openKey, resolvedKey)) {
        const hideFailed = await hidePrior(openKey);
        if (hideFailed !== undefined) {
          principalCertain = false;
          lastResolvedKey = undefined;
          return hideFailed;
        }
        const opened = await store.open(resolvedKey);
        if (!opened.ok) {
          principalCertain = false;
          lastResolvedKey = undefined;
          return opened;
        }
        principalCertain = true;
        lastResolvedKey = copyKey(resolvedKey);
        return applied("switched", lastResolvedKey);
      }

      if (openKey !== undefined && partitionKeysEqual(openKey, resolvedKey)) {
        principalCertain = true;
        lastResolvedKey = copyKey(resolvedKey);
        return applied("unchanged", lastResolvedKey);
      }

      const opened = await store.open(resolvedKey);
      if (!opened.ok) {
        return opened;
      }
      principalCertain = true;
      lastResolvedKey = copyKey(resolvedKey);
      return applied("opened", lastResolvedKey);
    },

    async markPrincipalUncertain() {
      const key = store.currentKey() ?? lastResolvedKey;
      principalCertain = false;
      lastResolvedKey = undefined;
      if (key !== undefined) {
        const hideFailed = await hidePrior(key);
        if (hideFailed !== undefined) {
          return hideFailed;
        }
      } else {
        store.close();
      }
      return applied("closed_hidden", undefined);
    },

    maySubmitPendingMutation() {
      return resolvedCurrentKey() !== undefined;
    },

    async revealSnapshot() {
      if (!principalCertain) {
        return rejected("principal_uncertain");
      }
      if (lastResolvedKey === undefined || resolvedCurrentKey() === undefined) {
        return rejected("online_resolution_required");
      }
      const snapshot = await store.read();
      if (!snapshot.ok) {
        return snapshot;
      }
      return { ok: true, value: snapshot.value };
    },
  };
}
