/**
 * TypeSpec `MessageArgument` readers for ScreenDocument LocalizedCopy (T236).
 * Opaque argument names are not Unicode-normalized.
 */

export const MAX_MESSAGE_ARGUMENTS = 16;
export const MAX_ARGUMENT_NAME_CHARS = 40;
export const MAX_TEXT_ARGUMENT_CHARS = 256;
export const MIN_NUMBER_ARGUMENT = -1_000_000_000;
export const MAX_NUMBER_ARGUMENT = 1_000_000_000;
export const INT32_MIN = -2_147_483_648;
export const INT32_MAX = 2_147_483_647;

export type TextMessageArgument = {
  readonly kind: "text";
  readonly name: string;
  readonly value: string;
};

export type IntegerMessageArgument = {
  readonly kind: "integer";
  readonly name: string;
  readonly value: number;
};

export type NumberMessageArgument = {
  readonly kind: "number";
  readonly name: string;
  readonly value: number;
};

export type MessageArgument =
  | TextMessageArgument
  | IntegerMessageArgument
  | NumberMessageArgument;

export type LocalizedCopyInput = {
  readonly messageId: string;
  readonly fallbackText: string;
  readonly arguments?: readonly MessageArgument[];
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isArgumentName(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length >= 1 &&
    value.length <= MAX_ARGUMENT_NAME_CHARS
  );
}

export function readMessageArgument(value: unknown): MessageArgument | undefined {
  if (!isRecord(value) || !isArgumentName(value.name)) {
    return undefined;
  }
  const name = value.name;
  if (value.kind === "text") {
    if (typeof value.value !== "string" || value.value.length > MAX_TEXT_ARGUMENT_CHARS) {
      return undefined;
    }
    return { kind: "text", name, value: value.value };
  }
  if (value.kind === "integer") {
    if (
      typeof value.value !== "number" ||
      !Number.isInteger(value.value) ||
      value.value < INT32_MIN ||
      value.value > INT32_MAX
    ) {
      return undefined;
    }
    return { kind: "integer", name, value: value.value };
  }
  if (value.kind === "number") {
    if (
      typeof value.value !== "number" ||
      !Number.isFinite(value.value) ||
      value.value < MIN_NUMBER_ARGUMENT ||
      value.value > MAX_NUMBER_ARGUMENT
    ) {
      return undefined;
    }
    return { kind: "number", name, value: value.value };
  }
  return undefined;
}

export function readMessageArguments(
  value: unknown,
): readonly MessageArgument[] | undefined {
  if (value === undefined) {
    return [];
  }
  if (!Array.isArray(value) || value.length > MAX_MESSAGE_ARGUMENTS) {
    return undefined;
  }
  const argumentsList: MessageArgument[] = [];
  const names = new Set<string>();
  for (const item of value) {
    const argument = readMessageArgument(item);
    if (argument === undefined || names.has(argument.name)) {
      return undefined;
    }
    names.add(argument.name);
    argumentsList.push(argument);
  }
  return argumentsList;
}

export function readLocalizedCopyInput(
  value: unknown,
): LocalizedCopyInput | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const messageId = value.messageId;
  const fallbackText = value.fallbackText;
  if (typeof messageId !== "string" || messageId.length < 1 || messageId.length > 80) {
    return undefined;
  }
  if (typeof fallbackText !== "string" || fallbackText.length > 512) {
    return undefined;
  }
  const argumentsList = readMessageArguments(value.arguments);
  if (argumentsList === undefined) {
    return undefined;
  }
  return argumentsList.length === 0
    ? { messageId, fallbackText }
    : { messageId, fallbackText, arguments: argumentsList };
}

export function pluralCountFrom(
  argumentsList: readonly MessageArgument[] | undefined,
): number | undefined {
  if (argumentsList === undefined) {
    return undefined;
  }
  const preferred = argumentsList.find(
    (argument): argument is IntegerMessageArgument | NumberMessageArgument =>
      (argument.kind === "integer" || argument.kind === "number") &&
      (argument.name === "n" ||
        argument.name === "count" ||
        argument.name === "current" ||
        argument.name === "total"),
  );
  if (preferred !== undefined) {
    return preferred.value;
  }
  const firstNumeric = argumentsList.find(
    (argument): argument is IntegerMessageArgument | NumberMessageArgument =>
      argument.kind === "integer" || argument.kind === "number",
  );
  return firstNumeric?.value;
}
