/**
 * Exposure gate (T213).
 *
 * FR-EXP-007: exposure occurs only when the assigned variant's required
 * interactive content is visible, present in the accessibility tree, and
 * operable. Constitution IV / RISK-007 / FR-EXP-006: assignment, document
 * receipt, and cache storage MUST NOT count as exposure — this module is the
 * client choke point that must pass before `experiment_variant_rendered`
 * (FR-EXP-009 meaning). FM-EXP-001: an assigned but unrendered variant records
 * no exposure.
 *
 * The caller MUST identify the required interactive control(s). This gate
 * never infers required-control identity by scanning the host for the first
 * operable descendant.
 *
 * Controller composition remains T217. Reconnect orchestration remains T226.
 * This module does not import Vue, a router, or a global state library.
 * ADR-0005 timing evidence is caller-supplied; this gate never invents elapsed
 * duration or substitutes wall-clock time.
 */

import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  emitExperimentVariantRendered,
  type EmitOnboardingEventResult,
  type ExperimentVariantRenderedInput,
  type ExposureRenderEvidence,
  type RenderTimingEvidence,
} from "./events";

export const EXPOSURE_GATE_REJECTION_REASONS = [
  "missing_host",
  "missing_required_control",
  "not_visible",
  "not_in_accessibility_tree",
  "not_operable",
] as const;

export type ExposureGateRejectionReason =
  (typeof EXPOSURE_GATE_REJECTION_REASONS)[number];

export type RequiredControlRef = Element | null | undefined;

export type ExposureGateSubject = {
  readonly host: Element | null | undefined;
  readonly requiredControls: RequiredControlRef | readonly RequiredControlRef[];
};

export type ExposureEvidenceObservation = {
  readonly visible: boolean;
  readonly inAccessibilityTree: boolean;
  readonly operable: boolean;
};

export type ExposureGateEvaluation =
  | {
      readonly ok: true;
      readonly reason?: undefined;
      readonly visible: true;
      readonly inAccessibilityTree: true;
      readonly operable: true;
    }
  | {
      readonly ok: false;
      readonly reason: ExposureGateRejectionReason;
      readonly visible: boolean;
      readonly inAccessibilityTree: boolean;
      readonly operable: boolean;
    };

export type GatedExperimentVariantRenderedInput = Omit<
  ExperimentVariantRenderedInput,
  "renderEvidence"
> & {
  readonly host: Element | null | undefined;
  readonly requiredControls: RequiredControlRef | readonly RequiredControlRef[];
  readonly timing: RenderTimingEvidence;
};

export type GatedEmitExperimentVariantRenderedResult =
  | EmitOnboardingEventResult
  | {
      readonly ok: false;
      readonly reason: "exposure_gate_rejected";
      readonly rejection: ExposureGateRejectionReason;
      readonly observation: ExposureEvidenceObservation;
    };

const HIDDEN_INPUT_TYPES = new Set(["hidden"]);

/** ARIA widget roles that themselves establish interactive semantics. */
const INTERACTIVE_WIDGET_ROLES = new Set([
  "button",
  "checkbox",
  "combobox",
  "link",
  "listbox",
  "menu",
  "menubar",
  "menuitem",
  "menuitemcheckbox",
  "menuitemradio",
  "radio",
  "searchbox",
  "slider",
  "spinbutton",
  "switch",
  "tab",
  "textbox",
  "tree",
  "treeitem",
]);

function isHtmlElement(value: EventTarget | null | undefined): value is HTMLElement {
  return value instanceof HTMLElement;
}

function ancestorHasAttribute(element: Element, name: string): boolean {
  return element.closest(`[${name}]`) !== null;
}

function computedStyle(element: Element): CSSStyleDeclaration | undefined {
  const view = element.ownerDocument.defaultView;
  if (view === null) {
    return undefined;
  }
  return view.getComputedStyle(element);
}

function isComputedVisuallyHidden(style: CSSStyleDeclaration): boolean {
  if (style.display === "none") {
    return true;
  }
  if (style.visibility === "hidden" || style.visibility === "collapse") {
    return true;
  }
  const opacity = Number.parseFloat(style.opacity);
  if (Number.isFinite(opacity) && opacity <= 0) {
    return true;
  }
  if (style.contentVisibility === "hidden") {
    return true;
  }
  return false;
}

function isVisuallyHidden(element: Element): boolean {
  if (!element.isConnected) {
    return true;
  }
  if (ancestorHasAttribute(element, "hidden")) {
    return true;
  }
  let current: Element | null = element;
  while (current !== null) {
    const style = computedStyle(current);
    if (style === undefined || isComputedVisuallyHidden(style)) {
      return true;
    }
    current = current.parentElement;
  }
  return false;
}

function isExcludedFromAccessibilityTree(element: Element): boolean {
  if (!element.isConnected) {
    return true;
  }
  if (ancestorHasAttribute(element, "hidden")) {
    return true;
  }
  if (ancestorHasAttribute(element, "inert")) {
    return true;
  }
  let current: Element | null = element;
  while (current !== null) {
    if (current.getAttribute("aria-hidden") === "true") {
      return true;
    }
    const style = computedStyle(current);
    if (style === undefined || isComputedVisuallyHidden(style)) {
      return true;
    }
    current = current.parentElement;
  }
  return false;
}

function isNativeFormControl(
  element: HTMLElement,
): element is
  | HTMLButtonElement
  | HTMLInputElement
  | HTMLSelectElement
  | HTMLTextAreaElement {
  return (
    element instanceof HTMLButtonElement ||
    element instanceof HTMLInputElement ||
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement
  );
}

function isOptionOrOptGroup(element: HTMLElement): boolean {
  return (
    element instanceof HTMLOptionElement || element instanceof HTMLOptGroupElement
  );
}

function owningSelectOrOptGroupIsDisabled(element: HTMLElement): boolean {
  const select = element.closest("select");
  if (select instanceof HTMLSelectElement && select.disabled) {
    return true;
  }
  const optgroup = element.closest("optgroup");
  if (optgroup instanceof HTMLOptGroupElement && optgroup.disabled) {
    return true;
  }
  return false;
}

function isDisabled(element: HTMLElement): boolean {
  if (element.getAttribute("aria-disabled") === "true") {
    return true;
  }
  if (element.closest("[aria-disabled='true']") !== null) {
    return true;
  }
  if (element.closest("fieldset[disabled]") !== null) {
    return true;
  }
  if (owningSelectOrOptGroupIsDisabled(element)) {
    return true;
  }
  if (isNativeFormControl(element) && element.disabled) {
    return true;
  }
  if (element instanceof HTMLFieldSetElement && element.disabled) {
    return true;
  }
  return false;
}

function parsedTabIndex(element: HTMLElement): number | undefined {
  const raw = element.getAttribute("tabindex");
  if (raw === null) {
    return undefined;
  }
  const value = Number.parseInt(raw, 10);
  return Number.isFinite(value) ? value : undefined;
}

function isNativelyInteractive(element: HTMLElement): boolean {
  // Options and optgroups are not independently keyboard-operable; the owning
  // select is the required control (FR-EXP-007).
  if (isOptionOrOptGroup(element)) {
    return false;
  }
  const tag = element.tagName;
  if (tag === "BUTTON" || tag === "SELECT" || tag === "TEXTAREA" || tag === "SUMMARY") {
    return true;
  }
  if (tag === "INPUT") {
    const type = element instanceof HTMLInputElement ? element.type : "";
    return !HIDDEN_INPUT_TYPES.has(type);
  }
  if (tag === "A") {
    return element.hasAttribute("href");
  }
  if (element.isContentEditable) {
    return true;
  }
  return false;
}

function hasExplicitInteractiveSemantics(element: HTMLElement): boolean {
  if (isNativelyInteractive(element)) {
    return true;
  }
  const role = element.getAttribute("role");
  return role !== null && INTERACTIVE_WIDGET_ROLES.has(role);
}

function isKeyboardFocusable(element: HTMLElement): boolean {
  const tabIndex = parsedTabIndex(element);
  if (tabIndex !== undefined && tabIndex < 0) {
    return false;
  }
  if (isNativelyInteractive(element)) {
    return true;
  }
  // Generic elements, including ARIA widgets, need an explicit non-negative
  // tabindex before they are keyboard-reachable. tabIndex alone is not
  // interactive semantics (F002).
  return tabIndex !== undefined && tabIndex >= 0;
}

function isKeyboardOperable(element: HTMLElement): boolean {
  if (!element.isConnected) {
    return false;
  }
  if (!hasExplicitInteractiveSemantics(element)) {
    return false;
  }
  if (!isKeyboardFocusable(element)) {
    return false;
  }
  if (ancestorHasAttribute(element, "inert")) {
    return false;
  }
  if (isDisabled(element)) {
    return false;
  }
  // FR-EXP-007: operability is not independent of visibility or the
  // accessibility tree. A hidden or aria-hidden enabled control is not the
  // required operable content.
  if (isVisuallyHidden(element) || isExcludedFromAccessibilityTree(element)) {
    return false;
  }
  return true;
}

function emptyObservation(): ExposureEvidenceObservation {
  return {
    visible: false,
    inAccessibilityTree: false,
    operable: false,
  };
}

function asRequiredControlList(
  value: RequiredControlRef | readonly RequiredControlRef[] | undefined,
): RequiredControlRef[] {
  if (value === undefined) {
    return [];
  }
  if (value === null || value instanceof Element) {
    return [value];
  }
  return [...value];
}

function isAssignedVariantControl(host: Element, control: Element): boolean {
  return host === control || host.contains(control);
}

function observeControl(control: HTMLElement): ExposureEvidenceObservation {
  return {
    visible: !isVisuallyHidden(control),
    inAccessibilityTree: !isExcludedFromAccessibilityTree(control),
    operable: isKeyboardOperable(control),
  };
}

function resolvedRequiredControls(
  host: Element,
  requiredControls: RequiredControlRef | readonly RequiredControlRef[],
): HTMLElement[] | undefined {
  const listed = asRequiredControlList(requiredControls);
  if (listed.length === 0) {
    return undefined;
  }
  const resolved: HTMLElement[] = [];
  for (const entry of listed) {
    if (!isHtmlElement(entry) || !isAssignedVariantControl(host, entry)) {
      return undefined;
    }
    resolved.push(entry);
  }
  return resolved;
}

function combineObservations(
  observations: readonly ExposureEvidenceObservation[],
): ExposureEvidenceObservation {
  return {
    visible: observations.every((item) => item.visible),
    inAccessibilityTree: observations.every((item) => item.inAccessibilityTree),
    operable: observations.every((item) => item.operable),
  };
}

/**
 * Observe FR-EXP-007 predicates on the assigned variant's required interactive
 * control(s). Missing, disconnected, or non-element hosts fail closed.
 * Missing, unnamed, or out-of-host required controls fail closed — the host is
 * never scanned for a substitute candidate.
 */
export function observeExposureEvidence(
  subject: ExposureGateSubject | null | undefined,
): ExposureEvidenceObservation {
  if (subject === null || subject === undefined) {
    return emptyObservation();
  }
  if (!(subject.host instanceof Element)) {
    return emptyObservation();
  }
  const controls = resolvedRequiredControls(subject.host, subject.requiredControls);
  if (controls === undefined) {
    return emptyObservation();
  }
  return combineObservations(controls.map(observeControl));
}

function rejectionReason(
  observation: ExposureEvidenceObservation,
  subject: ExposureGateSubject | null | undefined,
): ExposureGateRejectionReason {
  if (subject === null || subject === undefined || !(subject.host instanceof Element)) {
    return "missing_host";
  }
  if (resolvedRequiredControls(subject.host, subject.requiredControls) === undefined) {
    return "missing_required_control";
  }
  if (!observation.visible) {
    return "not_visible";
  }
  if (!observation.inAccessibilityTree) {
    return "not_in_accessibility_tree";
  }
  return "not_operable";
}

/**
 * Fail-closed FR-EXP-007 evaluation. All three predicates must be true on every
 * explicit required interactive control before exposure evidence is issued.
 */
export function evaluateExposureGate(
  subject: ExposureGateSubject | null | undefined,
): ExposureGateEvaluation {
  const observation = observeExposureEvidence(subject);
  if (
    observation.visible &&
    observation.inAccessibilityTree &&
    observation.operable
  ) {
    return {
      ok: true,
      visible: true,
      inAccessibilityTree: true,
      operable: true,
    };
  }
  return {
    ok: false,
    reason: rejectionReason(observation, subject),
    ...observation,
  };
}

export function exposureRenderEvidence(
  evaluation: Extract<ExposureGateEvaluation, { ok: true }>,
  timing: RenderTimingEvidence,
): ExposureRenderEvidence {
  return {
    visible: evaluation.visible,
    inAccessibilityTree: evaluation.inAccessibilityTree,
    operable: evaluation.operable,
    timing,
  };
}

function gateSubjectFromInput(
  input: GatedExperimentVariantRenderedInput,
): ExposureGateSubject {
  return {
    host: input.host,
    requiredControls: input.requiredControls,
  };
}

/**
 * Emit `experiment_variant_rendered` only after FR-EXP-007 evidence is
 * observed on the named required control(s) inside `host`. Assignment context
 * on `input` is not evidence (RISK-007).
 */
export async function emitGatedExperimentVariantRendered(
  api: AuthenticatedApiClient,
  input: GatedExperimentVariantRenderedInput,
): Promise<GatedEmitExperimentVariantRenderedResult> {
  const evaluation = evaluateExposureGate(gateSubjectFromInput(input));
  if (!evaluation.ok) {
    return {
      ok: false,
      reason: "exposure_gate_rejected",
      rejection: evaluation.reason,
      observation: {
        visible: evaluation.visible,
        inAccessibilityTree: evaluation.inAccessibilityTree,
        operable: evaluation.operable,
      },
    };
  }

  return emitExperimentVariantRendered(api, {
    eventId: input.eventId,
    occurredAt: input.occurredAt,
    onboardingSessionId: input.onboardingSessionId,
    applicationVersion: input.applicationVersion,
    screenDocumentId: input.screenDocumentId,
    correlationId: input.correlationId,
    experiment: input.experiment,
    operationId: input.operationId,
    renderEvidence: exposureRenderEvidence(evaluation, input.timing),
  });
}
