import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";

export type AccessState =
  | "eligible"
  | "consent_required"
  | "subscription_required"
  | "policy_unavailable";

export type PolicyDocument = {
  purpose: "terms" | "privacy";
  version: string;
  digest: string;
  locale: string;
  source: string;
  required: true;
};

export type PolicyState = {
  state: AccessState;
  emailVerified: boolean;
  documents: PolicyDocument[];
  adultConfirmed: boolean;
  analytics: boolean;
  marketing: boolean;
};

export const ACCOUNT_POLICY_SYNC_PATH = "/api/v1/account-policy/sync";
export const ACCOUNT_POLICY_ACCEPT_PATH = "/api/v1/account-policy/accept";
export const ACCOUNT_POLICY_CHOICES_PATH = "/api/v1/account-policy/choices";
export const ACCOUNT_POLICY_WITHDRAW_PATH = "/api/v1/account-policy/withdraw";

export const POLICY_MAX_RESPONSE_BYTES = 16_384;
export const POLICY_MAX_REQUEST_BYTES = 8_192;

const ACCESS_STATES: readonly AccessState[] = [
  "eligible",
  "consent_required",
  "subscription_required",
  "policy_unavailable",
];

const POLICY_STATE_KEYS = new Set([
  "state",
  "emailVerified",
  "documents",
  "adultConfirmed",
  "analytics",
  "marketing",
]);

const DOCUMENT_KEYS = new Set([
  "purpose",
  "version",
  "digest",
  "locale",
  "source",
  "required",
]);

const LEGAL_HREF = /^https:\/\/lewo\.app\/legal\/[a-zA-Z0-9/_.-]+$/;
const ISOLATED_LEGAL_HREF = /^https:\/\/test\.lewo\.app\/legal\/[a-zA-Z0-9/_.-]+$/;
const PRODUCTION_DOCUMENT_ORIGIN_CONTEXT = "lewo-prod";
const PRODUCTION_FIREBASE_PROJECT_ID = "lewo-prod";
const ISOLATED_DOCUMENT_ORIGIN_CONTEXT = "lewo-test";
const ISOLATED_FIREBASE_PROJECT_ID = "lewo-test";
const DIGEST = /^[a-f0-9]{64}$/;
const POLICY_ACTIONS = {
  sync: ACCOUNT_POLICY_SYNC_PATH,
  accept: ACCOUNT_POLICY_ACCEPT_PATH,
  choices: ACCOUNT_POLICY_CHOICES_PATH,
  withdraw: ACCOUNT_POLICY_WITHDRAW_PATH,
} as const;

export type PolicyAction = keyof typeof POLICY_ACTIONS;

export class PolicyClientError extends Error {
  constructor() {
    super("policy_unavailable");
    this.name = "PolicyClientError";
  }
}

function unavailable(): PolicyClientError {
  return new PolicyClientError();
}

function hasOnlyKeys(value: object, allowed: ReadonlySet<string>): boolean {
  return Object.keys(value).every((key) => allowed.has(key));
}

function isAccessState(value: unknown): value is AccessState {
  return (
    typeof value === "string" &&
    (ACCESS_STATES as readonly string[]).includes(value)
  );
}

function containsControlOrWhitespace(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code <= 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

function isBoundedDocumentSource(source: string): boolean {
  if (
    source.length < 1 ||
    source.length > 512 ||
    containsControlOrWhitespace(source) ||
    source.startsWith("//")
  ) {
    return false;
  }
  const scheme = /^([a-zA-Z][a-zA-Z0-9+.-]*):/.exec(source);
  if (scheme === null) {
    return false;
  }
  const name = scheme[1]?.toLowerCase();
  return name === "https" || name === "fixtures";
}

/**
 * Active legal-document allowlist for one inlined Vite pair.
 *
 * Isolated only when both values are exactly `lewo-test`. An unset context
 * keeps `LEGAL_HREF`; the project id does not select the origin. An explicit
 * `lewo-prod` context keeps `LEGAL_HREF` only when the project id is unset or
 * exactly `lewo-prod`. Any other explicit pair matches nothing and does not
 * fall back to the production pattern. Comparison is exact: values are not
 * trimmed or case-folded.
 */
function legalHrefForVitePair(
  documentOriginContext: unknown,
  firebaseProjectId: unknown,
): RegExp | undefined {
  if (
    documentOriginContext === ISOLATED_DOCUMENT_ORIGIN_CONTEXT &&
    firebaseProjectId === ISOLATED_FIREBASE_PROJECT_ID
  ) {
    return ISOLATED_LEGAL_HREF;
  }
  if (documentOriginContext === undefined) {
    return LEGAL_HREF;
  }
  if (
    documentOriginContext === PRODUCTION_DOCUMENT_ORIGIN_CONTEXT &&
    (firebaseProjectId === undefined ||
      firebaseProjectId === PRODUCTION_FIREBASE_PROJECT_ID)
  ) {
    return LEGAL_HREF;
  }
  return undefined;
}

export function safeDocumentHref(source: string): string | undefined {
  const pattern = activeLegalHrefPattern();
  return pattern !== undefined && pattern.test(source) ? source : undefined;
}

/**
 * True only for the isolated Vite pair that selects `ISOLATED_LEGAL_HREF`.
 * A production or mismatched pair is false, so the test-draft marker stays off.
 */
export function isIsolatedDocumentBuild(): boolean {
  return activeLegalHrefPattern() === ISOLATED_LEGAL_HREF;
}

function activeLegalHrefPattern(): RegExp | undefined {
  // Static `import.meta.env.VITE_*` access so Vite inlines the pair at build time.
  // Dynamic `import.meta.env[key]` is not replaced in production bundles.
  return legalHrefForVitePair(
    import.meta.env.VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT,
    import.meta.env.VITE_FIREBASE_PROJECT_ID,
  );
}

function parseDocument(value: unknown): PolicyDocument {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw unavailable();
  }
  if (!hasOnlyKeys(value, DOCUMENT_KEYS)) {
    throw unavailable();
  }
  const document = value as Record<string, unknown>;
  if (
    (document.purpose !== "terms" && document.purpose !== "privacy") ||
    typeof document.version !== "string" ||
    document.version.length < 1 ||
    document.version.length > 128 ||
    typeof document.digest !== "string" ||
    !DIGEST.test(document.digest) ||
    typeof document.locale !== "string" ||
    document.locale.length < 2 ||
    document.locale.length > 35 ||
    typeof document.source !== "string" ||
    !isBoundedDocumentSource(document.source) ||
    document.required !== true
  ) {
    throw unavailable();
  }
  return {
    purpose: document.purpose,
    version: document.version,
    digest: document.digest,
    locale: document.locale,
    source: document.source,
    required: true,
  };
}

export function parsePolicy(
  value: unknown,
  closedPreview = false,
): PolicyState {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw unavailable();
  }
  if (!hasOnlyKeys(value, POLICY_STATE_KEYS)) {
    throw unavailable();
  }
  const candidate = value as Record<string, unknown>;
  if (
    !isAccessState(candidate.state) ||
    typeof candidate.emailVerified !== "boolean" ||
    typeof candidate.adultConfirmed !== "boolean" ||
    typeof candidate.analytics !== "boolean" ||
    typeof candidate.marketing !== "boolean" ||
    !Array.isArray(candidate.documents) ||
    candidate.documents.length > 2
  ) {
    throw unavailable();
  }
  const purposes = new Set<PolicyDocument["purpose"]>();
  const documents = candidate.documents.map((document) => {
    const parsed = parseDocument(document);
    if (purposes.has(parsed.purpose)) {
      throw unavailable();
    }
    purposes.add(parsed.purpose);
    return parsed;
  });
  if (candidate.state === "eligible") {
    const validEvidence = closedPreview
      ? documents.length === 0
      : candidate.adultConfirmed && purposes.size === 2;
    if (!candidate.emailVerified || !validEvidence) {
      throw unavailable();
    }
  }
  return {
    state: candidate.state,
    emailVerified: candidate.emailVerified,
    documents,
    adultConfirmed: candidate.adultConfirmed,
    analytics: candidate.analytics,
    marketing: candidate.marketing,
  };
}

export class PolicyClient {
  private readonly http: AuthenticatedApiClient;

  constructor(
    tokens: AuthTokenProvider,
    transport?: typeof globalThis.fetch,
    origin?: string,
  ) {
    this.http = new AuthenticatedApiClient({
      auth: tokens,
      ...(transport === undefined ? {} : { fetch: transport }),
      ...(origin === undefined ? {} : { origin }),
    });
  }

  async request(action: PolicyAction, body?: object): Promise<PolicyState> {
    try {
      const init: {
        method: "POST";
        credentials: "same-origin";
        headers?: { "Content-Type": "application/json" };
        body?: string;
      } = { method: "POST", credentials: "same-origin" };
      if (body !== undefined) {
        const encoded = JSON.stringify(body);
        if (encoded.length > POLICY_MAX_REQUEST_BYTES) {
          throw unavailable();
        }
        init.headers = { "Content-Type": "application/json" };
        init.body = encoded;
      }
      const response = await this.http.request(POLICY_ACTIONS[action], init);
      if (!response.ok) {
        throw unavailable();
      }
      const text = await response.text();
      if (text.length > POLICY_MAX_RESPONSE_BYTES) {
        throw unavailable();
      }
      const closedPreview = response.headers.get("X-Lewo-Closed-Preview") === "true";
      return parsePolicy(JSON.parse(text) as unknown, closedPreview);
    } catch {
      throw unavailable();
    }
  }
}
