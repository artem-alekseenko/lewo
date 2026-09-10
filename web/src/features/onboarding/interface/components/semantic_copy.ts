/**
 * Client-owned LocalizedCopy / allowlisted action views for semantic screen
 * components (T196 notices, T197 selectors, T200 confirmation/submission).
 * Visible text is resolved from T236 catalogs by message ID, with NFC
 * fallbackText when a catalog entry or placeholder is missing.
 */

import {
  formatMessage,
  readMessageArguments,
  type MessageArgument,
} from "@/shared/i18n";

export type LocalizedCopyView = {
  readonly messageId: string;
  readonly fallbackText: string;
  readonly arguments?: readonly MessageArgument[];
};

export type ActionEmphasis = "primary" | "secondary" | "quiet";

export type AllowlistedActionType =
  | "advance"
  | "go_back"
  | "confirm_role"
  | "submit_language_profile"
  | "exit_onboarding";

export type AdvanceActionView = {
  readonly actionId: string;
  readonly actionType: "advance";
  readonly label: LocalizedCopyView;
  readonly emphasis: ActionEmphasis;
};

export type GoBackActionView = {
  readonly actionId: string;
  readonly actionType: "go_back";
  readonly label: LocalizedCopyView;
  readonly emphasis: ActionEmphasis;
};

export type ConfirmRoleActionView = {
  readonly actionId: string;
  readonly actionType: "confirm_role";
  readonly label: LocalizedCopyView;
  readonly emphasis: ActionEmphasis;
};

export type SubmitLanguageProfileActionView = {
  readonly actionId: string;
  readonly actionType: "submit_language_profile";
  readonly label: LocalizedCopyView;
  readonly emphasis: ActionEmphasis;
};

export type ExitOnboardingActionView = {
  readonly actionId: string;
  readonly actionType: "exit_onboarding";
  readonly label: LocalizedCopyView;
  readonly emphasis: ActionEmphasis;
};

const ACTION_EMPHASES: readonly ActionEmphasis[] = [
  "primary",
  "secondary",
  "quiet",
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isActionEmphasis(value: unknown): value is ActionEmphasis {
  return (
    typeof value === "string" &&
    (ACTION_EMPHASES as readonly string[]).includes(value)
  );
}

export function readLocalizedCopy(value: unknown): LocalizedCopyView | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const messageId = value.messageId;
  const fallbackText = value.fallbackText;
  if (typeof messageId !== "string" || messageId.length === 0) {
    return undefined;
  }
  if (typeof fallbackText !== "string") {
    return undefined;
  }
  const argumentsList = readMessageArguments(value.arguments);
  if (argumentsList === undefined || argumentsList.length === 0) {
    return { messageId, fallbackText };
  }
  return { messageId, fallbackText, arguments: argumentsList };
}

export function visibleCopyText(
  copy: LocalizedCopyView,
  locale?: string,
): string {
  return formatMessage(copy.messageId, {
    locale,
    arguments: copy.arguments,
    fallbackText: copy.fallbackText,
  });
}

function readTypedAction<ActionType extends AllowlistedActionType>(
  value: unknown,
  actionType: ActionType,
):
  | {
      readonly actionId: string;
      readonly actionType: ActionType;
      readonly label: LocalizedCopyView;
      readonly emphasis: ActionEmphasis;
    }
  | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const actionId = value.actionId;
  const label = readLocalizedCopy(value.label);
  const emphasis = value.emphasis;
  if (typeof actionId !== "string" || actionId.length === 0) {
    return undefined;
  }
  if (value.actionType !== actionType || label === undefined || !isActionEmphasis(emphasis)) {
    return undefined;
  }
  return { actionId, actionType, label, emphasis };
}

export function readAdvanceAction(value: unknown): AdvanceActionView | undefined {
  return readTypedAction(value, "advance");
}

export function readGoBackAction(value: unknown): GoBackActionView | undefined {
  return readTypedAction(value, "go_back");
}

export function readConfirmRoleAction(
  value: unknown,
): ConfirmRoleActionView | undefined {
  return readTypedAction(value, "confirm_role");
}

export function readSubmitLanguageProfileAction(
  value: unknown,
): SubmitLanguageProfileActionView | undefined {
  return readTypedAction(value, "submit_language_profile");
}

export function readExitOnboardingAction(
  value: unknown,
): ExitOnboardingActionView | undefined {
  return readTypedAction(value, "exit_onboarding");
}

export function actionButtonClass(
  block: string,
  element: string,
  emphasis: ActionEmphasis,
): string {
  return `${block}__${element} ${block}__${element}--${emphasis}`;
}

export function advanceButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return actionButtonClass(block, "advance", emphasis);
}

export function confirmButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return actionButtonClass(block, "confirm", emphasis);
}

export function backButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return actionButtonClass(block, "back", emphasis);
}

export function submitButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return actionButtonClass(block, "submit", emphasis);
}

export function exitButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return actionButtonClass(block, "exit", emphasis);
}
