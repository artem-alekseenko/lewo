namespace Lewo.Contracts.AccountPolicy.V1;

/** Current required Terms or Privacy Notice metadata. Optional choices are not documents. */
model Document {
  purpose: "terms" | "privacy";
  version: Version;
  digest: Digest;
  locale: Locale;
  source: DocumentSource;
  required: true;
}

/** Exact version and digest the caller claims to have accepted. */
model ExactDocument {
  purpose: "terms" | "privacy";
  version: Version;
  digest: Digest;
}

/**
 * Public policy projection. Unknown properties are rejected and cannot supply
 * identity authority (FR-010).
 */
model PolicyState {
  state: AccessState;
  emailVerified: boolean;
  @maxItems(2)
  documents: Document[];
  adultConfirmed: boolean;
  analytics: boolean;
  marketing: boolean;
}

/** Accept exact required Terms and Privacy versions plus explicit 18+ representation. */
model AcceptRequest {
  operationId: OperationId;
  @minItems(2)
  @maxItems(2)
  documents: ExactDocument[];
  adultConfirmed: true;
}

/** Update independent optional choices. These never gate eligibility. */
model ChoicesRequest {
  operationId: OperationId;
  analytics: boolean;
  marketing: boolean;
}

/** Withdraw previously recorded evidence or an optional choice. */
model WithdrawalRequest {
  operationId: OperationId;
  purpose: Purpose;
}
