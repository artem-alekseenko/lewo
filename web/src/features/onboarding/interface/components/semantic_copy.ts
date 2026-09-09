/**
 * Client-owned LocalizedCopy / advance-action views for semantic notice
 * components (T196). Message catalogues (T236) and action dispatch (T204)
 * are later tasks; visible text is NFC fallbackText only.
 */

export type LocalizedCopyView = {
  readonly messageId: string;
  readonly fallbackText: string;
};

export type ActionEmphasis = "primary" | "secondary" | "quiet";

export type AdvanceActionView = {
  readonly actionId: string;
  readonly actionType: "advance";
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
  return { messageId, fallbackText };
}

export function visibleCopyText(copy: LocalizedCopyView): string {
  return copy.fallbackText.normalize("NFC");
}

export function readAdvanceAction(value: unknown): AdvanceActionView | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const actionId = value.actionId;
  const actionType = value.actionType;
  const label = readLocalizedCopy(value.label);
  const emphasis = value.emphasis;
  if (typeof actionId !== "string" || actionId.length === 0) {
    return undefined;
  }
  if (actionType !== "advance" || label === undefined || !isActionEmphasis(emphasis)) {
    return undefined;
  }
  return { actionId, actionType, label, emphasis };
}

export function advanceButtonClass(
  block: string,
  emphasis: ActionEmphasis,
): string {
  return `${block}__advance ${block}__advance--${emphasis}`;
}
