/** Single schema or application validation issue with a JSON pointer path. */
export type ContractIssue = {
  path: string;
  message: string;
  keyword?: string;
};

/** Result of parsing wire JSON against generated contract schemas. */
export type ContractParseResult<T> =
  | { ok: true; value: T }
  | { ok: false; issues: ContractIssue[] };

export type AccountAccessUnavailable = {
  code: "account_access_unavailable";
  messageId: string;
  correlationId: string;
  context?: {
    retryable: false;
  };
};

export type OnboardingEvent = Record<string, unknown>;
/** TypeSpec `OnboardingEventIngestionResult` (AJV-validated at the contract boundary). */
export type OnboardingEventIngestionResult = Record<string, unknown>;
/** Versioned client support declaration (AJV-validated at the contract boundary). */
export type ClientCapabilities = Record<string, unknown>;
export type ScreenDocument = Record<string, unknown>;
/** Canonical product language profile projection (AJV-validated at the contract boundary). */
export type LanguageProfileView = Record<string, unknown>;
/** TypeSpec `ProfileMutationRequest` (AJV-validated at the contract boundary). */
export type ProfileMutationRequest = Record<string, unknown>;
export type ProfileMutationResult = Record<string, unknown>;

/** Text-only forward-compatible ScreenDocument extension section. */
export type ExtensionSection = {
  extensionId: string;
  componentType: string;
  extensionVersion: number;
  variant: string;
  skippable: true;
  copy: {
    messageId: string;
    fallbackText: string;
    arguments?: unknown[];
  };
};

/** Client-supported extension capability tuple. */
export type ExtensionCapabilitySupport = {
  componentType: string;
  versions: number[];
  variants: string[];
};

export type ExtensionClassification =
  | { kind: "supported"; extension: ExtensionSection }
  | {
      kind: "skipped_unsupported";
      extensionId: string;
      componentType: string;
      extensionVersion: number;
      variant: string;
    };
