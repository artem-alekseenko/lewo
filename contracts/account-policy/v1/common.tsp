namespace Lewo.Contracts.AccountPolicy.V1;

/** Public access/consent projection. Internal principal keys are never serialized. */
enum AccessState {
  eligible,
  consent_required,
  subscription_required,
  policy_unavailable,
}

/** Withdrawal and evidence purposes. Required documents use terms and privacy only. */
enum Purpose {
  terms,
  privacy,
  adult,
  analytics,
  marketing,
}

@minLength(1)
@maxLength(128)
scalar Version extends string;

@pattern("^[a-f0-9]{64}$")
scalar Digest extends string;

/** Client-generated idempotency key for one mutation attempt. */
@format("uuid")
scalar OperationId extends string;

/** Syntactically bounded locale; canonical BCP 47 is an application invariant. */
@minLength(2)
@maxLength(35)
scalar Locale extends string;

/** Safe document source reference. Never legal document body text. */
@minLength(1)
@maxLength(512)
scalar DocumentSource extends string;
