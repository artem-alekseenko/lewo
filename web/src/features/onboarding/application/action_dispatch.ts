/**
 * Semantic action dispatch (T204).
 *
 * FR-SCR-004: a candidate dispatches only when its action type belongs to the
 * closed v1 union and the document's versioned action allowlist.
 * FR-SCR-005 / FM-SCR-003: executable code, scripts, HTML/CSS, platform view
 * classes, arbitrary URLs, unrestricted navigation, and unrestricted client commands
 * are never executed. Dispatch keys come from T195 classification, never from
 * an untrusted raw actionType string.
 *
 * This module does not own controller states (T214), form persistence (T205),
 * or profile submit orchestration (T211). It does not import Vue, a router, or
 * a global state library.
 */

import {
  classifyDeclarativeAction,
  findForbiddenContent,
  type ScreenActionType,
  type ScreenAllowlistsView,
} from "../interface/renderer/registry";

export const SEMANTIC_ACTION_DISPATCH_REASONS = [
  "forbidden",
  "missing_handler",
] as const;

export type SemanticActionDispatchReason =
  (typeof SEMANTIC_ACTION_DISPATCH_REASONS)[number];

export type AllowlistedDispatchedAction = {
  readonly actionId: string;
  readonly actionType: ScreenActionType;
  readonly action: Readonly<Record<string, unknown>>;
  readonly localContext: Readonly<Record<string, unknown>> | undefined;
};

export type SemanticActionHandler = (
  dispatched: AllowlistedDispatchedAction,
) => void;

export type SemanticActionHandlers = {
  readonly [Type in ScreenActionType]?: SemanticActionHandler;
};

export type SemanticActionDispatchResult =
  | {
      readonly kind: "dispatched";
      readonly actionType: ScreenActionType;
      readonly actionId: string;
    }
  | {
      readonly kind: "rejected";
      readonly reason: SemanticActionDispatchReason;
      readonly actionType: string | undefined;
      readonly emitDiagnostic: true;
    };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readActionId(value: unknown): string | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const actionId = value.actionId;
  return typeof actionId === "string" && actionId.length > 0
    ? actionId
    : undefined;
}

/**
 * Vue components emit either a ScreenAction record or a wrapper whose
 * `action` field is that record plus client-owned local context (FR-SCR-003).
 */
function splitCandidate(candidate: unknown): {
  readonly action: unknown;
  readonly localContext: Record<string, unknown> | undefined;
} {
  if (!isRecord(candidate)) {
    return { action: candidate, localContext: undefined };
  }
  if ("actionType" in candidate) {
    return { action: candidate, localContext: undefined };
  }
  if (isRecord(candidate.action) && "actionType" in candidate.action) {
    const localContext: Record<string, unknown> = {};
    for (const [key, nested] of Object.entries(candidate)) {
      if (key === "action") {
        continue;
      }
      localContext[key] = nested;
    }
    return {
      action: candidate.action,
      localContext:
        Object.keys(localContext).length === 0 ? undefined : localContext,
    };
  }
  return { action: candidate, localContext: undefined };
}

function rejected(
  reason: SemanticActionDispatchReason,
  actionType: string | undefined,
): SemanticActionDispatchResult {
  return { kind: "rejected", reason, actionType, emitDiagnostic: true };
}

/**
 * Classify `candidate` against the document allowlists and invoke at most one
 * allowlisted handler. Unknown, non-allowlisted, and forbidden candidates
 * return without invoking any handler (profile mutation is out of scope).
 */
export function dispatchSemanticAction(
  candidate: unknown,
  allowlists: ScreenAllowlistsView,
  handlers: SemanticActionHandlers,
): SemanticActionDispatchResult {
  if (findForbiddenContent(candidate)) {
    const split = splitCandidate(candidate);
    const classification = classifyDeclarativeAction(split.action, allowlists);
    return rejected("forbidden", classification.actionType);
  }

  const { action, localContext } = splitCandidate(candidate);
  const classification = classifyDeclarativeAction(action, allowlists);
  if (classification.kind !== "allowlisted") {
    return rejected("forbidden", classification.actionType);
  }

  const actionId = readActionId(action);
  if (actionId === undefined || !isRecord(action)) {
    return rejected("forbidden", classification.actionType);
  }

  const handler = handlers[classification.actionType];
  if (handler === undefined) {
    return rejected("missing_handler", classification.actionType);
  }

  handler({
    actionId,
    actionType: classification.actionType,
    action,
    localContext,
  });

  return {
    kind: "dispatched",
    actionType: classification.actionType,
    actionId,
  };
}

export function createSemanticActionDispatcher(
  handlers: SemanticActionHandlers,
): {
  dispatch(
    candidate: unknown,
    allowlists: ScreenAllowlistsView,
  ): SemanticActionDispatchResult;
} {
  return {
    dispatch(candidate, allowlists) {
      return dispatchSemanticAction(candidate, allowlists, handlers);
    },
  };
}
