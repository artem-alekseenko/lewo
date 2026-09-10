/**
 * Onboarding focus management (T237, FR-A11Y-002..005).
 *
 * Vue owns keyboard order, visible focus targeting, and error association
 * (research §7 / ADR-0003). ScreenDocument does not select focus behavior.
 * RTL keeps this DOM/tab sequence; `rtl.ts` declares `dir` so layout mirrors.
 */
import {
  nextTick,
  toValue,
  watch,
  type MaybeRefOrGetter,
} from "vue";

export const FOCUS_CONTROL_ID_PREFIX = "onboarding-control-";

export const FOCUS_LANGUAGE_FIELDS = [
  "nativeLanguage",
  "learningLanguage",
  "targetLanguages",
] as const;

export type FocusLanguageField = (typeof FOCUS_LANGUAGE_FIELDS)[number];

export type FocusLanguageRole = "native" | "learning" | "target";

export type FocusFieldAttrs = {
  readonly id: string;
  readonly "data-focus-field": FocusLanguageField;
};

export type ControlAccessibilityAttrs = {
  readonly "aria-labelledby": string;
  readonly "aria-required"?: "true";
  readonly "aria-invalid"?: "true";
  readonly "aria-describedby"?: string;
};

export const VALIDATION_SUBMIT_KINDS = ["local_validation", "validation"] as const;

export type ValidationSubmitKind = (typeof VALIDATION_SUBMIT_KINDS)[number];

export type ValidationSubmitIssue = {
  readonly code: string;
  readonly field: string;
  readonly messageId: string;
  readonly arguments?: readonly {
    readonly kind: "text";
    readonly name: string;
    readonly value: string;
  }[];
};

export type ValidationSubmitResult =
  | {
      readonly ok: false;
      readonly kind: "local_validation";
      readonly issues: readonly ValidationSubmitIssue[];
    }
  | {
      readonly ok: false;
      readonly kind: "validation";
      readonly code: string;
      readonly messageId?: string;
      readonly context?: { readonly field?: string };
    }
  | {
      readonly ok: boolean;
      readonly kind: string;
    };

const FIELD_BY_VALIDATION_CODE: {
  readonly [code: string]: FocusLanguageField;
} = {
  native_language_required: "nativeLanguage",
  learning_language_required: "learningLanguage",
  native_language_is_target: "targetLanguages",
  target_language_required: "targetLanguages",
  target_language_limit_exceeded: "targetLanguages",
  duplicate_target_language: "targetLanguages",
};

const FIELD_BY_ROLE: {
  readonly [Role in FocusLanguageRole]: FocusLanguageField;
} = {
  native: "nativeLanguage",
  learning: "learningLanguage",
  target: "targetLanguages",
};

const ROLE_BY_FIELD: {
  readonly [Field in FocusLanguageField]: FocusLanguageRole;
} = {
  nativeLanguage: "native",
  learningLanguage: "learning",
  targetLanguages: "target",
};

const TABBABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

export function isFocusLanguageField(
  value: string,
): value is FocusLanguageField {
  return (FOCUS_LANGUAGE_FIELDS as readonly string[]).includes(value);
}

export function languageRoleForField(
  field: string,
): FocusLanguageRole | undefined {
  return isFocusLanguageField(field) ? ROLE_BY_FIELD[field] : undefined;
}

export function fieldForLanguageRole(
  role: FocusLanguageRole,
): FocusLanguageField {
  return FIELD_BY_ROLE[role];
}

export function controlIdForField(field: FocusLanguageField): string {
  return `${FOCUS_CONTROL_ID_PREFIX}${field}`;
}

export function controlHrefForField(field: string): string | undefined {
  return isFocusLanguageField(field)
    ? `#${controlIdForField(field)}`
    : undefined;
}

export function isValidationSubmitKind(
  kind: string,
): kind is ValidationSubmitKind {
  return (VALIDATION_SUBMIT_KINDS as readonly string[]).includes(kind);
}

export function fieldForValidationIssueCode(
  code: string,
  contextField?: string,
): FocusLanguageField | undefined {
  if (contextField !== undefined && isFocusLanguageField(contextField)) {
    return contextField;
  }
  return FIELD_BY_VALIDATION_CODE[code];
}

export function errorIdForIssue(
  field: string,
  code: string,
): string | undefined {
  if (!isFocusLanguageField(field) || code.length === 0) {
    return undefined;
  }
  return `onboarding-error-${field}-${code}`;
}

export type FocusSectionHost = {
  readonly componentType: string;
  readonly component?: unknown;
};

const ALL_LANGUAGE_FIELD_COMPONENT_TYPES = new Set<string>([
  "compact_language_profile_selector",
  "guided_language_profile_selection_fallback",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function fieldsHostedBySection(
  section: FocusSectionHost,
): readonly FocusLanguageField[] {
  const type = section.componentType;
  if (ALL_LANGUAGE_FIELD_COMPONENT_TYPES.has(type)) {
    return FOCUS_LANGUAGE_FIELDS;
  }
  if (type === "native_language_selector_fallback") {
    return ["nativeLanguage"];
  }
  if (type === "learning_language_selector_fallback") {
    return ["learningLanguage"];
  }
  if (type === "target_language_selector_fallback") {
    return ["targetLanguages"];
  }
  if (type === "language_role_selector") {
    const role = isRecord(section.component) ? section.component.role : undefined;
    if (role === "native" || role === "learning" || role === "target") {
      return [fieldForLanguageRole(role)];
    }
  }
  return [];
}

export function sectionHostsField(
  section: FocusSectionHost,
  field: string,
): boolean {
  return (
    isFocusLanguageField(field) &&
    fieldsHostedBySection(section).includes(field)
  );
}

export function firstInvalidRequiredSectionIndex(
  sections: readonly FocusSectionHost[],
  issues: readonly { readonly field: string }[],
): number | undefined {
  for (const issue of issues) {
    const index = sections.findIndex((section) =>
      sectionHostsField(section, issue.field),
    );
    if (index >= 0) {
      return index;
    }
  }
  return undefined;
}

export function validationIssuesForSection(
  section: FocusSectionHost | undefined,
  issues: readonly ValidationSubmitIssue[],
): readonly ValidationSubmitIssue[] {
  if (section === undefined) {
    return [];
  }
  return issues.filter((issue) => sectionHostsField(section, issue.field));
}

export function isFailedValidationSubmit(
  result: ValidationSubmitResult | null | undefined,
): boolean {
  return (
    result !== null &&
    result !== undefined &&
    result.ok === false &&
    isValidationSubmitKind(result.kind)
  );
}

/**
 * Identity of the current failed validation submit. A new result object on
 * each failed submit (including repeats while the summary stays visible)
 * must move focus back to the error summary (FR-A11Y-003).
 */
export function errorSummaryFocusKey(
  result: ValidationSubmitResult | null | undefined,
): unknown {
  return isFailedValidationSubmit(result) ? result : undefined;
}

export function validationIssuesFromSubmitResult(
  result: ValidationSubmitResult | null | undefined,
): readonly ValidationSubmitIssue[] {
  if (result === null || result === undefined || result.ok) {
    return [];
  }
  if (result.kind === "local_validation" && "issues" in result) {
    return result.issues;
  }
  if (result.kind === "validation" && "code" in result) {
    const field =
      fieldForValidationIssueCode(result.code, result.context?.field) ??
      result.context?.field ??
      result.code;
    return [
      {
        code: result.code,
        field,
        messageId: result.messageId ?? `validation.${result.code}`,
      },
    ];
  }
  return [];
}

export function fieldAttrsForRole(
  role: FocusLanguageRole | undefined,
): FocusFieldAttrs | undefined {
  if (role === undefined) {
    return undefined;
  }
  const field = fieldForLanguageRole(role);
  return {
    id: controlIdForField(field),
    "data-focus-field": field,
  };
}

export function fieldAttrsForField(
  field: FocusLanguageField,
): FocusFieldAttrs {
  return {
    id: controlIdForField(field),
    "data-focus-field": field,
  };
}

export function joinDescribedBy(
  ...ids: Array<string | undefined>
): string | undefined {
  const present = ids.filter(
    (id): id is string => typeof id === "string" && id.length > 0,
  );
  return present.length === 0 ? undefined : present.join(" ");
}

export type RequiredAriaAttr = {
  readonly "aria-required"?: "true";
};

export const AT_LEAST_ONE_TARGET_INSTRUCTION_MESSAGE_ID =
  "validation.target_language_required";

export const AT_LEAST_ONE_TARGET_INSTRUCTION_FALLBACK =
  "Choose at least one target language.";

export function atLeastOneSelectionInstructionId(controlId: string): string {
  return `${controlId}-at-least-one`;
}

/**
 * `aria-required` is allowed on radiogroup, not on role=group (checkbox sets).
 * Target languages require at least one selection (FR-LS-007), not every
 * checkbox. Announce that group constraint with accessible instructions and
 * error association (FR-A11Y-004, WCAG 4.1.2).
 */
export function selectionContainerRequiredAttr(
  multiple: boolean,
): RequiredAriaAttr {
  return multiple ? {} : { "aria-required": "true" };
}

/**
 * Individual options are never required. `aria-required` on every checkbox
 * would announce unselected optional targets as mandatory.
 */
export function selectionOptionRequiredAttr(
  _multiple: boolean,
): RequiredAriaAttr {
  return {};
}

export function controlAccessibilityAttrs(options: {
  readonly labelledBy: string;
  readonly required?: boolean;
  readonly invalid?: boolean;
  readonly describedBy?: string;
}): ControlAccessibilityAttrs {
  return {
    "aria-labelledby": options.labelledBy,
    ...(options.required === false ? {} : { "aria-required": "true" as const }),
    ...(options.invalid === true ? { "aria-invalid": "true" as const } : {}),
    ...(options.describedBy === undefined || options.describedBy.length === 0
      ? {}
      : { "aria-describedby": options.describedBy }),
  };
}

export function isNativelyFocusable(element: HTMLElement): boolean {
  const tag = element.tagName;
  if (tag === "BUTTON" || tag === "SELECT" || tag === "TEXTAREA") {
    return !element.hasAttribute("disabled");
  }
  if (tag === "INPUT") {
    return !element.hasAttribute("disabled") && element.getAttribute("type") !== "hidden";
  }
  if (tag === "A") {
    return element.hasAttribute("href");
  }
  return false;
}

export function focusElement(
  element: HTMLElement | null | undefined,
): boolean {
  if (element === null || element === undefined || !element.isConnected) {
    return false;
  }
  if (!isNativelyFocusable(element) && !element.hasAttribute("tabindex")) {
    element.tabIndex = -1;
  }
  element.focus();
  return document.activeElement === element;
}

export function findStepHeading(root: ParentNode | null | undefined): HTMLElement | null {
  if (root === null || root === undefined) {
    return null;
  }
  const required = root.querySelector(".onboarding-view__required") ?? root;
  const heading = required.querySelector("h1, h2, h3");
  return heading instanceof HTMLElement ? heading : null;
}

export function findErrorSummary(
  root: ParentNode | null | undefined,
): HTMLElement | null {
  if (root === null || root === undefined) {
    return null;
  }
  const summary = root.querySelector('[role="alert"]');
  return summary instanceof HTMLElement ? summary : null;
}

export function findControlForField(
  root: ParentNode | null | undefined,
  field: string,
): HTMLElement | null {
  if (root === null || root === undefined || !isFocusLanguageField(field)) {
    return null;
  }
  const byId = root.querySelector(`#${controlIdForField(field)}`);
  if (byId instanceof HTMLElement) {
    return byId;
  }
  const byField = root.querySelector(`[data-focus-field="${field}"]`);
  return byField instanceof HTMLElement ? byField : null;
}

export function focusStepHeading(
  root: ParentNode | null | undefined,
): boolean {
  return focusElement(findStepHeading(root));
}

export function focusErrorSummary(
  root: ParentNode | null | undefined,
): boolean {
  return focusElement(findErrorSummary(root));
}

export function followErrorSummaryLink(
  root: ParentNode | null | undefined,
  field: string,
): boolean {
  return focusElement(findControlForField(root, field));
}

function isAriaHidden(element: Element): boolean {
  return (
    element.getAttribute("aria-hidden") === "true" ||
    element.closest("[aria-hidden='true']") !== null
  );
}

function isUnavailableForTab(element: HTMLElement): boolean {
  if (isAriaHidden(element) || element.hasAttribute("hidden")) {
    return true;
  }
  if ("inert" in element && element.inert) {
    return true;
  }
  if (element.getAttribute("aria-disabled") === "true") {
    return true;
  }
  const style = element.ownerDocument.defaultView?.getComputedStyle(element);
  if (style === undefined) {
    return false;
  }
  return style.display === "none" || style.visibility === "hidden";
}

export function tabbableElements(root: ParentNode): HTMLElement[] {
  const nodes = root.querySelectorAll(TABBABLE_SELECTOR);
  const stops: HTMLElement[] = [];
  for (const node of nodes) {
    if (!(node instanceof HTMLElement) || isUnavailableForTab(node)) {
      continue;
    }
    stops.push(node);
  }
  return stops;
}

/**
 * Next Tab/Shift+Tab stop inside `root`. `null` at the host boundary means
 * focus must leave the flow rather than wrap (FR-A11Y-002, no keyboard trap).
 */
export function nextTabTarget(
  root: ParentNode,
  current: Element | null,
  shiftKey: boolean,
): HTMLElement | null {
  const stops = tabbableElements(root);
  if (stops.length === 0) {
    return null;
  }
  const index =
    current instanceof HTMLElement ? stops.indexOf(current) : -1;
  if (shiftKey) {
    if (index <= 0) {
      return null;
    }
    return stops[index - 1] ?? null;
  }
  if (index === -1) {
    return stops[0] ?? null;
  }
  if (index >= stops.length - 1) {
    return null;
  }
  return stops[index + 1] ?? null;
}

/**
 * Tab must not be captured at the host boundary. Selection, confirmation,
 * correction, and submission stay in native tab order (FR-A11Y-002).
 */
export function shouldPreventTabKey(_event: KeyboardEvent): boolean {
  return false;
}

async function focusWithRetries(
  host: HTMLElement | null | undefined,
  attemptFocus: (root: HTMLElement) => boolean,
): Promise<void> {
  if (host === null || host === undefined) {
    return;
  }
  for (let attempt = 0; attempt < 8; attempt += 1) {
    await nextTick();
    if (attemptFocus(host)) {
      return;
    }
  }
}

export function useOnboardingFocus(options: {
  readonly root: MaybeRefOrGetter<HTMLElement | null | undefined>;
  readonly stepKey: MaybeRefOrGetter<string | undefined>;
  readonly errorSummaryFocusKey: MaybeRefOrGetter<unknown>;
}): void {
  watch(
    [
      () => toValue(options.root),
      () => toValue(options.stepKey),
      () => toValue(options.errorSummaryFocusKey),
    ],
    async ([host, stepKey, summaryKey], previous) => {
      if (host === null || host === undefined) {
        return;
      }
      const summaryChanged =
        summaryKey !== undefined &&
        summaryKey !== null &&
        summaryKey !== false &&
        summaryKey !== previous?.[2];
      if (summaryChanged) {
        await focusWithRetries(host, focusErrorSummary);
        return;
      }
      if (stepKey === undefined) {
        return;
      }
      const stepChanged = previous?.[1] !== stepKey;
      const hostAppeared = previous?.[0] !== host;
      if (!stepChanged && !hostAppeared) {
        return;
      }
      await focusWithRetries(host, focusStepHeading);
    },
    { flush: "post" },
  );
}
