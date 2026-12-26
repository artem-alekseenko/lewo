namespace Lewo.Contracts.AuthenticatedLanguageProfileOnboarding.V1;

/** Contract major carried on documents and events. */
alias ContractMajor = 1;

/**
 * Server-generated pseudonymous account partition identifier.
 * It is a server-generated UUIDv4, opaque to clients, and used only for local account
 * partitioning and related public profile/screen responses.
 * It is not ProductUserId, an authentication credential, authorization evidence, or a
 * telemetry label. UUID version 4 remains an application invariant beyond TypeSpec
 * `@format("uuid")` structural shape.
 */
@format("uuid")
scalar AccountBindingId extends string;

/** Client-generated identifier for one authorized profile-mutation attempt. */
@format("uuid")
scalar OperationId extends string;

/** Client-generated idempotency identifier for one onboarding event. */
@format("uuid")
scalar EventId extends string;

@format("uuid")
scalar ScreenDocumentId extends string;
@format("uuid")
scalar OnboardingSessionId extends string;
@format("uuid")
scalar LanguageSetId extends string;
@format("uuid")
scalar AssignmentId extends string;
@format("uuid")
scalar TimingAnchorId extends string;

@minLength(1)
@maxLength(128)
scalar LanguageOptionId extends string;

/** Syntactically bounded tag; canonical BCP 47 validation is an application invariant. */
@minLength(2)
@maxLength(35)
scalar LanguageTag extends string;

@minLength(1)
@maxLength(80)
scalar MessageId extends string;

@minLength(1)
@maxLength(80)
scalar SemanticId extends string;

@format("uuid")
scalar CorrelationId extends string;

@minLength(1)
@maxLength(128)
scalar CatalogSnapshotId extends string;

@minLength(1)
@maxLength(128)
scalar ExperimentKey extends string;

@minLength(1)
@maxLength(128)
scalar ExperimentVersion extends string;

@minLength(1)
@maxLength(128)
scalar SchemaVersion extends string;

@minLength(1)
@maxLength(4096)
scalar OpaqueTimingToken extends string;

@minLength(1)
@maxLength(64)
scalar FieldPath extends string;

@minLength(1)
@maxLength(64)
scalar ValidationCode extends string;

@minLength(1)
@maxLength(40)
scalar MessageArgumentName extends string;

@maxLength(256)
scalar MessageTextArgumentValue extends string;

scalar MessageIntegerArgumentValue extends int32;

@minValue(-1000000000)
@maxValue(1000000000)
scalar MessageNumberArgumentValue extends float64;

alias TextDirection = "ltr" | "rtl";

/** Platform-neutral client discriminator. Web is the only consumer implemented by this feature. */
alias ClientPlatform = "web" | "android" | "ios";

model TextMessageArgument {
  kind: "text";
  name: MessageArgumentName;
  value: MessageTextArgumentValue;
}

model IntegerMessageArgument {
  kind: "integer";
  name: MessageArgumentName;
  value: MessageIntegerArgumentValue;
}

model NumberMessageArgument {
  kind: "number";
  name: MessageArgumentName;
  value: MessageNumberArgumentValue;
}

/** Bounded typed localization argument for text, plural, and number formatting. */
@TypeSpec.JsonSchema.oneOf
union MessageArgument {
  text: TextMessageArgument,
  integer: IntegerMessageArgument,
  number: NumberMessageArgument,
}

/** Client-rendered copy refers to a client-owned message catalogue and has a safe text fallback. */
model LocalizedCopy {
  messageId: MessageId;

  @maxLength(512)
  fallbackText: string;

  @maxItems(16)
  @TypeSpec.JsonSchema.uniqueItems
  arguments?: MessageArgument[];
}

/** Server-issued timing anchor. The token is opaque to clients. */
model TimingAnchor {
  anchorId: TimingAnchorId;
  anchoredAt: utcDateTime;

  /** Evidence deadline, no later than seven days after the document's latest valid render. */
  expiresAt: utcDateTime;
  token: OpaqueTimingToken;
}

/** Evidence tied to a server-issued anchor and a client monotonic elapsed duration. */
model AnchoredElapsedTimingEvidence {
  anchorId: TimingAnchorId;
  token: OpaqueTimingToken;
  elapsedMilliseconds: uint32;

  /** Diagnostic wall-clock value only; never a canonical experiment timestamp. */
  clientOccurredAt?: utcDateTime;
}

/**
 * Lost monotonic baseline (reload, restart, or unacceptable sleep).
 * Never carries elapsed milliseconds and never falls back to wall time.
 */
model ClockDiscontinuityTimingEvidence {
  anchorId: TimingAnchorId;
  token: OpaqueTimingToken;
  kind: "clock_discontinuity";

  /** Diagnostic wall-clock value only; never a canonical experiment timestamp. */
  clientOccurredAt?: utcDateTime;
}

/** Client render timing: bounded elapsed evidence or clock discontinuity. */
@TypeSpec.JsonSchema.oneOf
union RenderTimingEvidence {
  elapsed: AnchoredElapsedTimingEvidence,
  clockDiscontinuity: ClockDiscontinuityTimingEvidence,
}

/** Stable language catalogue embedded in a ScreenDocument for bounded offline use. */
model LanguageOption {
  optionId: LanguageOptionId;
  tag: LanguageTag;
  baseLanguage: LanguageTag;

  @minLength(4)
  @maxLength(4)
  script?: string;

  @minLength(2)
  @maxLength(3)
  region?: string;

  direction: TextDirection;

  @minItems(1)
  @maxItems(3)
  @TypeSpec.JsonSchema.uniqueItems
  supportedRoles: ("native" | "learning" | "target")[];

  supportStatus: "supported" | "unsupported_for_new_selection";
  requiresExplicitScript: boolean;
  displayName: LocalizedCopy;

  @maxLength(128)
  nativeName?: string;
}

model LanguageCatalogSnapshot {
  snapshotId: CatalogSnapshotId;
  version: uint32;
  generatedAt: utcDateTime;

  @minItems(1)
  @maxItems(512)
  @TypeSpec.JsonSchema.uniqueItems
  languages: LanguageOption[];
}
