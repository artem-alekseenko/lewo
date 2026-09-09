/**
 * ScreenDocument renderer registry (T195).
 *
 * FR-SCR-004: component types, variants, and declarative actions must belong to
 * the document's versioned allowlists and the closed v1 unions.
 * FR-SCR-005: executable code, scripts, HTML/CSS, platform view classes,
 * arbitrary URLs, unrestricted navigation, and unrestricted client commands are
 * never looked up or executed.
 * FM-SCR-001: unknown optional sections are skipped.
 * FM-SCR-002: unsupported required sections use a declared independent fallback,
 * otherwise the fixed safe local fallback.
 * FM-SCR-003: forbidden actions/values are not executed; the client uses the
 * safe local fallback and reports that a diagnostic event is required.
 *
 * Vue components are registered by later tasks (T202/T203). This module is the
 * allowlist lookup and fail-closed classification only. It does not dispatch
 * actions (T204), mount views, or import a router or global state library.
 */

export const SCREEN_COMPONENT_TYPES = [
  "role_explanation",
  "language_role_selector",
  "compact_language_profile_selector",
  "guided_language_profile_selection_fallback",
  "language_profile_confirmation",
  "language_profile_submission",
  "text_notice_fallback",
  "native_language_selector_fallback",
  "learning_language_selector_fallback",
  "target_language_selector_fallback",
  "profile_summary_fallback",
  "submission_fallback",
  "progress_indicator",
  "validation_summary",
] as const;

export type ScreenComponentType = (typeof SCREEN_COMPONENT_TYPES)[number];

export const SCREEN_VARIANTS = ["default", "guided", "compact"] as const;

export type ScreenVariant = (typeof SCREEN_VARIANTS)[number];

export const SCREEN_ACTION_TYPES = [
  "advance",
  "go_back",
  "confirm_role",
  "submit_language_profile",
  "exit_onboarding",
] as const;

export type ScreenActionType = (typeof SCREEN_ACTION_TYPES)[number];

/** Known optional v1 component types (progress and validation summary). */
export const KNOWN_OPTIONAL_COMPONENT_TYPES = [
  "progress_indicator",
  "validation_summary",
] as const;

export type KnownOptionalComponentType =
  (typeof KNOWN_OPTIONAL_COMPONENT_TYPES)[number];

/**
 * Keys that must never appear on a renderable ScreenDocument subtree
 * (FR-SCR-005, constitution III, ADR-0003). Comparison is case-insensitive.
 */
export const FORBIDDEN_COMPONENT_KEYS = [
  "script",
  "scripts",
  "javascript",
  "code",
  "executable",
  "html",
  "innerhtml",
  "markup",
  "css",
  "style",
  "url",
  "href",
  "src",
  "uri",
  "viewclass",
  "view_class",
  "platformview",
  "platformviewclass",
  "navigation",
  "navigateto",
  "command",
  "commands",
] as const;

const FORBIDDEN_KEY_SET = new Set<string>(FORBIDDEN_COMPONENT_KEYS);

const FORBIDDEN_URI_SCHEME =
  /^(?:javascript|data|vbscript|file|https?|about):/i;

export const RENDERER_REGISTRY_ERROR_CODES = [
  "unknown_component_type",
  "duplicate_component_type",
  "missing_renderer",
] as const;

export type RendererRegistryErrorCode =
  (typeof RENDERER_REGISTRY_ERROR_CODES)[number];

const RENDERER_REGISTRY_ERROR_MESSAGES: {
  readonly [Code in RendererRegistryErrorCode]: string;
} = {
  unknown_component_type: "renderer.unknown_component_type",
  duplicate_component_type: "renderer.duplicate_component_type",
  missing_renderer: "renderer.missing_renderer",
};

export function isScreenComponentType(
  value: unknown,
): value is ScreenComponentType {
  return (
    typeof value === "string" &&
    (SCREEN_COMPONENT_TYPES as readonly string[]).includes(value)
  );
}

export function isScreenVariant(value: unknown): value is ScreenVariant {
  return (
    typeof value === "string" &&
    (SCREEN_VARIANTS as readonly string[]).includes(value)
  );
}

export function isScreenActionType(value: unknown): value is ScreenActionType {
  return (
    typeof value === "string" &&
    (SCREEN_ACTION_TYPES as readonly string[]).includes(value)
  );
}

export function isKnownOptionalComponentType(
  value: unknown,
): value is KnownOptionalComponentType {
  return (
    typeof value === "string" &&
    (KNOWN_OPTIONAL_COMPONENT_TYPES as readonly string[]).includes(value)
  );
}

export function isRendererRegistryErrorCode(
  value: unknown,
): value is RendererRegistryErrorCode {
  return (
    typeof value === "string" &&
    (RENDERER_REGISTRY_ERROR_CODES as readonly string[]).includes(value)
  );
}

export class RendererRegistryError extends Error {
  readonly code: RendererRegistryErrorCode;

  constructor(code: RendererRegistryErrorCode) {
    const resolved: RendererRegistryErrorCode = isRendererRegistryErrorCode(code)
      ? code
      : "unknown_component_type";
    super(RENDERER_REGISTRY_ERROR_MESSAGES[resolved]);
    this.name = "RendererRegistryError";
    this.code = resolved;
  }
}

export function isRendererRegistryError(
  error: unknown,
): error is RendererRegistryError {
  return error instanceof RendererRegistryError;
}

export type ScreenAllowlistsView = {
  readonly version: number;
  readonly components: ReadonlySet<string>;
  readonly variants: ReadonlySet<string>;
  readonly actions: ReadonlySet<string>;
};

export type ActionClassification =
  | { kind: "allowlisted"; actionType: ScreenActionType }
  | { kind: "forbidden"; actionType: string | undefined };

/**
 * Safe-fallback reasons aligned with SafeFallbackRenderedEvent (contracts events).
 * `document_expired` / `cached_document_invalid` are owned by later resolve/cache
 * tasks; this registry emits only render-time incompatibility reasons.
 */
export type RendererSafeFallbackReason =
  | "unsupported_required_component"
  | "unsupported_required_action"
  | "document_incompatible";

export type RenderedSection = {
  readonly kind: "render";
  readonly sectionId: string;
  readonly source: "primary" | "fallback" | "optional";
  readonly componentType: ScreenComponentType;
  readonly variant: ScreenVariant;
  readonly renderer: unknown;
  readonly component: Record<string, unknown>;
};

export type SkippedOptionalSection = {
  readonly kind: "skip";
  readonly reason: "unknown_optional" | "unsupported_optional";
  readonly sectionId?: string;
};

export type SafeLocalFallbackPlan = {
  readonly kind: "safe_local_fallback";
  readonly reason: RendererSafeFallbackReason;
  readonly failedSectionId?: string;
  readonly emitDiagnostic: true;
};

export type DocumentRenderPlan =
  | {
      readonly kind: "render";
      readonly required: readonly RenderedSection[];
      readonly optional: readonly (RenderedSection | SkippedOptionalSection)[];
    }
  | SafeLocalFallbackPlan;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readString(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

function looksLikeForbiddenUri(value: string): boolean {
  const trimmed = value.trim();
  if (FORBIDDEN_URI_SCHEME.test(trimmed)) {
    return true;
  }
  return trimmed.startsWith("//") && trimmed.length > 2;
}

function hasForbiddenKey(key: string): boolean {
  return FORBIDDEN_KEY_SET.has(key.toLowerCase());
}

/**
 * Recursively detect FR-SCR-005 forbidden keys and URI values on a renderable
 * subtree. Does not execute or interpolate any discovered value.
 */
export function findForbiddenContent(value: unknown): boolean {
  if (typeof value === "string") {
    return looksLikeForbiddenUri(value);
  }
  if (Array.isArray(value)) {
    return value.some(findForbiddenContent);
  }
  if (!isRecord(value)) {
    return false;
  }
  for (const [key, nested] of Object.entries(value)) {
    if (hasForbiddenKey(key)) {
      return true;
    }
    if (findForbiddenContent(nested)) {
      return true;
    }
  }
  return false;
}

function collectByPredicate(
  value: unknown,
  predicate: (record: Record<string, unknown>) => boolean,
  into: Record<string, unknown>[],
): void {
  if (Array.isArray(value)) {
    for (const item of value) {
      collectByPredicate(item, predicate, into);
    }
    return;
  }
  if (!isRecord(value)) {
    return;
  }
  if (predicate(value)) {
    into.push(value);
  }
  for (const nested of Object.values(value)) {
    collectByPredicate(nested, predicate, into);
  }
}

function collectComponents(value: unknown): Record<string, unknown>[] {
  const found: Record<string, unknown>[] = [];
  collectByPredicate(value, (record) => "componentType" in record, found);
  return found;
}

function collectActions(value: unknown): Record<string, unknown>[] {
  const found: Record<string, unknown>[] = [];
  collectByPredicate(value, (record) => "actionType" in record, found);
  return found;
}

export function classifyDeclarativeAction(
  action: unknown,
  allowlists: ScreenAllowlistsView,
): ActionClassification {
  if (!isRecord(action)) {
    return { kind: "forbidden", actionType: undefined };
  }
  const actionType = readString(action.actionType);
  if (!isScreenActionType(actionType) || !allowlists.actions.has(actionType)) {
    return { kind: "forbidden", actionType };
  }
  if (findForbiddenContent(action)) {
    return { kind: "forbidden", actionType };
  }
  return { kind: "allowlisted", actionType };
}

export function readScreenAllowlists(
  document: unknown,
): ScreenAllowlistsView | undefined {
  if (!isRecord(document) || !isRecord(document.allowlists)) {
    return undefined;
  }
  const raw = document.allowlists;
  if (
    typeof raw.version !== "number" ||
    !Array.isArray(raw.components) ||
    !Array.isArray(raw.variants) ||
    !Array.isArray(raw.actions)
  ) {
    return undefined;
  }
  const components = raw.components.filter(
    (item): item is string => typeof item === "string",
  );
  const variants = raw.variants.filter(
    (item): item is string => typeof item === "string",
  );
  const actions = raw.actions.filter(
    (item): item is string => typeof item === "string",
  );
  if (components.length === 0 || variants.length === 0 || actions.length === 0) {
    return undefined;
  }
  if (
    components.length !== raw.components.length ||
    variants.length !== raw.variants.length ||
    actions.length !== raw.actions.length
  ) {
    return undefined;
  }
  return {
    version: raw.version,
    components: new Set(components),
    variants: new Set(variants),
    actions: new Set(actions),
  };
}

function capabilityTuple(component: Record<string, unknown>): string {
  const componentType = readString(component.componentType) ?? "";
  const variant = readString(component.variant) ?? "";
  const actions = collectActions(component)
    .map((action) => readString(action.actionType) ?? "")
    .sort()
    .join(",");
  return `${componentType}|${variant}|${actions}`;
}

function componentAllowlisted(
  component: Record<string, unknown>,
  allowlists: ScreenAllowlistsView,
): boolean {
  const componentType = component.componentType;
  const variant = component.variant;
  if (
    !isScreenComponentType(componentType) ||
    !allowlists.components.has(componentType)
  ) {
    return false;
  }
  if (!isScreenVariant(variant) || !allowlists.variants.has(variant)) {
    return false;
  }
  for (const nested of collectComponents(component)) {
    const nestedType = nested.componentType;
    const nestedVariant = nested.variant;
    if (
      !isScreenComponentType(nestedType) ||
      !allowlists.components.has(nestedType) ||
      !isScreenVariant(nestedVariant) ||
      !allowlists.variants.has(nestedVariant)
    ) {
      return false;
    }
  }
  for (const action of collectActions(component)) {
    if (classifyDeclarativeAction(action, allowlists).kind !== "allowlisted") {
      return false;
    }
  }
  return true;
}

function readSectionId(section: Record<string, unknown>): string | undefined {
  return readString(section.sectionId) ?? readString(section.componentId);
}

function asComponent(
  value: unknown,
): Record<string, unknown> | undefined {
  return isRecord(value) && "componentType" in value ? value : undefined;
}

function safeFallback(
  reason: RendererSafeFallbackReason,
  failedSectionId?: string,
): SafeLocalFallbackPlan {
  return {
    kind: "safe_local_fallback",
    reason,
    ...(failedSectionId === undefined ? {} : { failedSectionId }),
    emitDiagnostic: true,
  };
}

function unsupportedReason(
  component: Record<string, unknown>,
  allowlists: ScreenAllowlistsView,
): RendererSafeFallbackReason {
  for (const action of collectActions(component)) {
    const classification = classifyDeclarativeAction(action, allowlists);
    if (classification.kind === "forbidden") {
      if (
        classification.actionType !== undefined &&
        isScreenActionType(classification.actionType)
      ) {
        return "unsupported_required_action";
      }
      return "document_incompatible";
    }
  }
  return "unsupported_required_component";
}

/**
 * Allowlisted renderer lookup. Registrations are explicit; the constructor
 * starts empty so T202/T203 can populate the guided and compact indexes.
 */
export class RendererRegistry {
  private readonly renderers = new Map<ScreenComponentType, unknown>();

  register(componentType: ScreenComponentType, renderer: unknown): void {
    if (!isScreenComponentType(componentType)) {
      throw new RendererRegistryError("unknown_component_type");
    }
    if (renderer === null || renderer === undefined) {
      throw new RendererRegistryError("missing_renderer");
    }
    if (this.renderers.has(componentType)) {
      throw new RendererRegistryError("duplicate_component_type");
    }
    this.renderers.set(componentType, renderer);
  }

  rendererFor(componentType: ScreenComponentType): unknown | undefined {
    return this.renderers.get(componentType);
  }

  isRegistered(componentType: ScreenComponentType): boolean {
    return this.renderers.has(componentType);
  }

  /**
   * Classify a declarative action against the closed union and document
   * allowlists. Forbidden results MUST NOT be dispatched (T204).
   */
  classifyAction(
    action: unknown,
    allowlists: ScreenAllowlistsView,
  ): ActionClassification {
    return classifyDeclarativeAction(action, allowlists);
  }

  resolveDocument(document: unknown): DocumentRenderPlan {
    const allowlists = readScreenAllowlists(document);
    if (!allowlists || !isRecord(document)) {
      return safeFallback("document_incompatible");
    }

    const requiredSections = document.requiredSections;
    if (!Array.isArray(requiredSections) || requiredSections.length === 0) {
      return safeFallback("document_incompatible");
    }

    const renderable = [
      ...requiredSections,
      ...(Array.isArray(document.optionalSections)
        ? document.optionalSections
        : []),
    ];
    if (renderable.some(findForbiddenContent)) {
      return safeFallback("document_incompatible");
    }

    const required: RenderedSection[] = [];
    for (const item of requiredSections) {
      const resolved = this.resolveRequiredSection(item, allowlists);
      if (resolved.kind === "safe_local_fallback") {
        return resolved;
      }
      required.push(resolved);
    }

    const optional: Array<RenderedSection | SkippedOptionalSection> = [];
    if (Array.isArray(document.optionalSections)) {
      for (const item of document.optionalSections) {
        const resolved = this.resolveOptionalSection(item, allowlists);
        if (resolved.kind === "safe_local_fallback") {
          return resolved;
        }
        optional.push(resolved);
      }
    }

    return { kind: "render", required, optional };
  }

  private resolveRequiredSection(
    value: unknown,
    allowlists: ScreenAllowlistsView,
  ): RenderedSection | SafeLocalFallbackPlan {
    if (!isRecord(value)) {
      return safeFallback("document_incompatible");
    }
    const sectionId = readSectionId(value) ?? "required";
    const primary = asComponent(value.primary);
    const fallback = asComponent(value.fallback);
    if (primary === undefined || fallback === undefined) {
      return safeFallback("document_incompatible", sectionId);
    }
    if (findForbiddenContent(primary) || findForbiddenContent(fallback)) {
      return safeFallback("document_incompatible", sectionId);
    }

    const primaryRender = this.lookupSupported(primary, allowlists);
    if (primaryRender !== undefined) {
      return {
        kind: "render",
        sectionId,
        source: "primary",
        ...primaryRender,
        component: primary,
      };
    }

    const fallbackRender = this.lookupSupported(fallback, allowlists);
    if (
      fallbackRender !== undefined &&
      capabilityTuple(fallback) !== capabilityTuple(primary)
    ) {
      return {
        kind: "render",
        sectionId,
        source: "fallback",
        ...fallbackRender,
        component: fallback,
      };
    }

    return safeFallback(unsupportedReason(primary, allowlists), sectionId);
  }

  private resolveOptionalSection(
    value: unknown,
    allowlists: ScreenAllowlistsView,
  ): RenderedSection | SkippedOptionalSection | SafeLocalFallbackPlan {
    if (!isRecord(value)) {
      return { kind: "skip", reason: "unknown_optional" };
    }
    if (findForbiddenContent(value)) {
      return safeFallback("document_incompatible", readSectionId(value));
    }

    const component = asComponent(value) ?? asComponent(value.primary);
    const componentType = component?.componentType;
    if (!isScreenComponentType(componentType)) {
      return {
        kind: "skip",
        reason: "unknown_optional",
        sectionId: readSectionId(value),
      };
    }
    if (!isKnownOptionalComponentType(componentType)) {
      return {
        kind: "skip",
        reason: "unknown_optional",
        sectionId: readSectionId(value),
      };
    }
    if (component === undefined) {
      return {
        kind: "skip",
        reason: "unknown_optional",
        sectionId: readSectionId(value),
      };
    }

    const rendered = this.lookupSupported(component, allowlists);
    if (rendered === undefined) {
      return {
        kind: "skip",
        reason: "unsupported_optional",
        sectionId: readSectionId(value) ?? readString(component.componentId),
      };
    }
    return {
      kind: "render",
      sectionId: readSectionId(value) ?? readString(component.componentId) ?? componentType,
      source: "optional",
      ...rendered,
      component,
    };
  }

  private lookupSupported(
    component: Record<string, unknown>,
    allowlists: ScreenAllowlistsView,
  ):
    | { componentType: ScreenComponentType; variant: ScreenVariant; renderer: unknown }
    | undefined {
    if (findForbiddenContent(component) || !componentAllowlisted(component, allowlists)) {
      return undefined;
    }
    const componentType = component.componentType;
    const variant = component.variant;
    if (!isScreenComponentType(componentType) || !isScreenVariant(variant)) {
      return undefined;
    }
    const renderer = this.renderers.get(componentType);
    if (renderer === undefined) {
      return undefined;
    }
    return { componentType, variant, renderer };
  }
}

export function createRendererRegistry(): RendererRegistry {
  return new RendererRegistry();
}
