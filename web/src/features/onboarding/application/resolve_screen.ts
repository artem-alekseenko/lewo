/**
 * Screen resolve client (T208).
 *
 * FR-SCR-006: ClientCapabilities reports platform, application version, supported
 * schema versions, component types, variants, actions, and requested presentation
 * locale. T195 closed unions / registry registrations are the support source.
 * T189: POST goes through AuthenticatedApiClient (exactly one bearer; tokens are
 * never persisted here). T134: `POST /api/v1/onboarding/screen-documents:resolve`.
 *
 * OperationId minting stays in T207; this module only sends an already-created ID.
 * Controller states (T214), submit orchestration (T211), and profile API (T209)
 * are out of scope. This module does not import Vue, a router, or a global state
 * library.
 */

import { isOperationId, type OperationId } from "./operation_id";
import {
  SCREEN_ACTION_TYPES,
  SCREEN_COMPONENT_TYPES,
  SCREEN_VARIANTS,
  type RendererRegistry,
  type ScreenActionType,
  type ScreenComponentType,
  type ScreenVariant,
} from "../interface/renderer/registry";
import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type {
  ClientCapabilities,
  ContractIssue,
  ExtensionCapabilitySupport,
  ScreenDocument,
} from "@/shared/contracts/types";
import {
  parseApiError,
  parseClientCapabilities,
  parseScreenDocument,
} from "@/shared/contracts/validate";
import {
  DEFAULT_PRESENTATION_LOCALE,
  PRESENTATION_LOCALES,
  resolvePresentationLocale,
} from "@/shared/i18n";

/** TypeSpec `resolveOnboardingScreenDocument` path (ADR-0003 `/api/v1`). */
export const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";

/** FR-SEC-002: ScreenDocument values MUST be at most 256 KiB. */
export const MAX_SCREEN_DOCUMENT_BYTES = 256 * 1024;

export const WEB_CLIENT_PLATFORM = "web" as const;

export const WEB_CONTRACT_MAJOR = 1 as const;

/** v1 document schema the web client can consume (fixtures use `"1"`). */
export const WEB_DOCUMENT_SCHEMA_VERSIONS = ["1"] as const;

/**
 * Web package version reported as `applicationVersion`. Callers may override.
 * Must remain 1–64 characters per ClientCapabilities.
 */
export const DEFAULT_WEB_APPLICATION_VERSION = "0.1.0";

/** Default requested locale; supported locales come from T236 catalogs. */
export { DEFAULT_PRESENTATION_LOCALE };

/**
 * Map the host language onto a catalog locale. Playwright localization e2e
 * (T240) sets `navigator.language` via `test.use({ locale })`. Unknown tags
 * fail closed to English rather than inventing a catalog.
 */
function requestedPresentationLocaleFromHost(): string {
  if (typeof navigator === "undefined") {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  const language = navigator.language;
  if (typeof language !== "string" || language.length === 0) {
    return DEFAULT_PRESENTATION_LOCALE;
  }
  return resolvePresentationLocale(language);
}

export const RESOLVE_SCREEN_FAILURE_REASONS = [
  "invalid_operation_id",
  "invalid_capabilities",
  "oversized_document",
  "invalid_document",
  "screen_compatibility_unavailable",
  "api_error",
  "invalid_error",
] as const;

export type ResolveScreenFailureReason =
  (typeof RESOLVE_SCREEN_FAILURE_REASONS)[number];

export type ReportedClientCapabilities = {
  readonly contractMajor: typeof WEB_CONTRACT_MAJOR;
  readonly platform: typeof WEB_CLIENT_PLATFORM;
  readonly applicationVersion: string;
  readonly requestedPresentationLocale: string;
  readonly documentSchemaVersions: readonly string[];
  readonly supportedComponents: readonly ScreenComponentType[];
  readonly supportedActions: readonly ScreenActionType[];
  readonly supportedVariants: readonly ScreenVariant[];
  readonly supportedLocales: readonly string[];
  readonly supportedExtensions?: readonly ExtensionCapabilitySupport[];
};

export type ReportClientCapabilitiesOptions = {
  readonly applicationVersion?: string;
  readonly requestedPresentationLocale?: string;
  readonly supportedLocales?: readonly string[];
  readonly supportedExtensions?: readonly ExtensionCapabilitySupport[];
  /**
   * When provided, report only registered component types and omit `compact`
   * unless `compact_language_profile_selector` is registered.
   */
  readonly registry?: Pick<RendererRegistry, "isRegistered">;
};

export type ResolveScreenDocumentInput = {
  readonly operationId: OperationId | string;
  readonly capabilities?: ReportedClientCapabilities;
  readonly capabilitiesOptions?: ReportClientCapabilitiesOptions;
};

export type ResolveScreenResult =
  | { readonly ok: true; readonly document: ScreenDocument }
  | {
      readonly ok: false;
      readonly reason: ResolveScreenFailureReason;
      readonly status?: number;
      readonly error?: Record<string, unknown>;
      readonly issues?: readonly ContractIssue[];
    };

function copyUnique<T>(values: readonly T[]): T[] {
  return [...new Set(values)];
}

function supportedComponentsFrom(
  registry: Pick<RendererRegistry, "isRegistered"> | undefined,
): ScreenComponentType[] {
  if (registry === undefined) {
    return [...SCREEN_COMPONENT_TYPES];
  }
  return SCREEN_COMPONENT_TYPES.filter((componentType) =>
    registry.isRegistered(componentType),
  );
}

function supportedVariantsFrom(
  components: readonly ScreenComponentType[],
): ScreenVariant[] {
  const compactRegistered = components.includes(
    "compact_language_profile_selector",
  );
  return SCREEN_VARIANTS.filter(
    (variant) => variant !== "compact" || compactRegistered,
  );
}

/**
 * Build the ClientCapabilities body this web client reports (FR-SCR-006).
 * Platform is always `web`. Support lists come from T195 closed unions, optionally
 * filtered to a live renderer registry.
 */
export function reportClientCapabilities(
  options: ReportClientCapabilitiesOptions = {},
): ReportedClientCapabilities {
  const supportedComponents = supportedComponentsFrom(options.registry);
  const requestedPresentationLocale =
    options.requestedPresentationLocale ?? requestedPresentationLocaleFromHost();
  const supportedLocales = copyUnique(
    options.supportedLocales ?? PRESENTATION_LOCALES,
  );
  const capabilities: ReportedClientCapabilities = {
    contractMajor: WEB_CONTRACT_MAJOR,
    platform: WEB_CLIENT_PLATFORM,
    applicationVersion:
      options.applicationVersion ?? DEFAULT_WEB_APPLICATION_VERSION,
    requestedPresentationLocale,
    documentSchemaVersions: [...WEB_DOCUMENT_SCHEMA_VERSIONS],
    supportedComponents,
    supportedActions: [...SCREEN_ACTION_TYPES],
    supportedVariants: supportedVariantsFrom(supportedComponents),
    supportedLocales,
  };

  if (
    options.supportedExtensions !== undefined &&
    options.supportedExtensions.length > 0
  ) {
    return {
      ...capabilities,
      supportedExtensions: options.supportedExtensions,
    };
  }
  return capabilities;
}

function rejected(
  reason: ResolveScreenFailureReason,
  extras: Omit<
    Extract<ResolveScreenResult, { ok: false }>,
    "ok" | "reason"
  > = {},
): ResolveScreenResult {
  return { ok: false, reason, ...extras };
}

function capabilitiesForRequest(
  input: ResolveScreenDocumentInput,
): ReportedClientCapabilities {
  return input.capabilities ?? reportClientCapabilities(input.capabilitiesOptions);
}

async function readBoundedBody(
  response: Response,
): Promise<
  | { kind: "ok"; value: unknown; bytes: number }
  | { kind: "oversized"; bytes: number }
  | { kind: "invalid_json"; bytes: number }
> {
  const buffer = await response.arrayBuffer();
  const bytes = buffer.byteLength;
  if (bytes > MAX_SCREEN_DOCUMENT_BYTES) {
    return { kind: "oversized", bytes };
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true }).decode(buffer);
  } catch {
    return { kind: "invalid_json", bytes };
  }
  if (text.length === 0) {
    return { kind: "invalid_json", bytes };
  }
  try {
    return { kind: "ok", value: JSON.parse(text) as unknown, bytes };
  } catch {
    return { kind: "invalid_json", bytes };
  }
}

/**
 * Resolve one ScreenDocument for the already-created OperationId.
 * Auth/transport failures from AuthenticatedApiClient propagate fail-closed.
 */
export async function resolveScreenDocument(
  api: AuthenticatedApiClient,
  input: ResolveScreenDocumentInput,
): Promise<ResolveScreenResult> {
  if (!isOperationId(input.operationId)) {
    return rejected("invalid_operation_id");
  }

  const reported = capabilitiesForRequest(input);
  const parsedCapabilities = parseClientCapabilities(reported);
  if (!parsedCapabilities.ok) {
    return rejected("invalid_capabilities", { issues: parsedCapabilities.issues });
  }

  const requestJson = {
    operationId: input.operationId,
    capabilities: parsedCapabilities.value,
  };

  const response = await api.request(SCREEN_RESOLVE_PATH, {
    method: "POST",
    headers: {
      Accept: "application/json",
      "Content-Type": "application/json",
    },
    body: JSON.stringify(requestJson),
  });

  const body = await readBoundedBody(response);
  if (body.kind === "oversized") {
    return rejected("oversized_document", { status: response.status });
  }

  if (response.status === 200) {
    if (body.kind !== "ok") {
      return rejected("invalid_document", { status: 200 });
    }
    const parsed = parseScreenDocument(body.value);
    if (!parsed.ok) {
      return rejected("invalid_document", {
        status: 200,
        issues: parsed.issues,
      });
    }
    return { ok: true, document: parsed.value };
  }

  if (body.kind !== "ok") {
    return rejected("invalid_error", { status: response.status });
  }

  const parsedError = parseApiError(body.value);
  if (!parsedError.ok) {
    return rejected("invalid_error", {
      status: response.status,
      issues: parsedError.issues,
    });
  }

  const error = parsedError.value;
  if (
    response.status === 406 &&
    error.code === "screen_compatibility_unavailable"
  ) {
    return rejected("screen_compatibility_unavailable", {
      status: 406,
      error,
    });
  }

  return rejected("api_error", { status: response.status, error });
}

export type ScreenResolveClient = {
  reportCapabilities(
    options?: ReportClientCapabilitiesOptions,
  ): ReportedClientCapabilities;
  resolve(input: ResolveScreenDocumentInput): Promise<ResolveScreenResult>;
};

export function createScreenResolveClient(
  api: AuthenticatedApiClient,
): ScreenResolveClient {
  return {
    reportCapabilities(options) {
      return reportClientCapabilities(options);
    },
    resolve(input) {
      return resolveScreenDocument(api, input);
    },
  };
}

export type { ClientCapabilities, OperationId };
