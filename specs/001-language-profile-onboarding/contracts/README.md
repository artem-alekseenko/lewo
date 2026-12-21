# Authenticated language profile onboarding contracts

This TypeSpec project is the canonical external wire-contract source for API v1,
`ScreenDocument`, language-profile mutations, onboarding events, ingestion
results, and typed errors. The service uses provider-neutral bearer
authentication; identity-provider token details are intentionally outside the
wire contract. The only account-scoped identifier exposed publicly is the
pseudonymous `AccountBindingId`. `ProductUserId` remains internal to backend
authorization and persistence.

Run `npm ci` followed by `npm run check` and `npm run generate` to produce
OpenAPI 3.1 and JSON Schema artifacts under `generated/openapi/` and
`generated/json-schema/`. Those files, SDK inputs, and derived documentation are
generated artifacts: do not edit them manually. Commit the complete generated
trees; they are not Git-ignored. TypeSpec source in this directory remains the
canonical external wire-contract source.

## Generated-artifact reproducibility gate

The authoritative executable regeneration and reproducibility gate is:

```bash
bash scripts/contracts/verify-generated.sh
```

Run it from the repository root. The script is the only canonical executable
implementation of the complete procedure. The `contracts-rust-web` CI job MUST
invoke it and fail on any unexplained drift or nondeterminism. With release
protocol v2, run **CI** manually on the ref to verify and leave the recovery
inputs blank. The default and v1 protocols also run this job automatically on
pull requests and pushes covered by CI.

The script verifies, in order:

1. lockfile installation (`npm ci`);
2. compiler-only `npm run check` (warnings as errors);
3. a path and SHA-256 snapshot of the `generated/` tree under review, which
   must contain only regular files and directories with newline-free names
   (a symbolic link, other special entry or newline-bearing name in any
   generated tree fails the gate);
4. clean regeneration after removing `generated/`;
5. required OpenAPI and JSON Schema outputs;
6. regenerated tree equals the snapshot (any drift, hand edit, missing or
   unexpected generated file fails; on a clean checkout the snapshot is `HEAD`,
   and before a commit it is the candidate change);
7. second clean temporary-copy compiler check (`npm ci`, `npm run check`);
8. second clean generation in the temporary copy;
9. complete generated-tree relative-path comparison;
10. byte-hash (SHA-256) comparison of the complete generated tree, including
    `generated/openapi/`, `generated/json-schema/`, and any other reviewed
    generated output.

Illustrative local sequence (defer to the script for the authoritative gate):

```bash
npm ci --prefix specs/001-language-profile-onboarding/contracts
npm run check --prefix specs/001-language-profile-onboarding/contracts
npm run generate --prefix specs/001-language-profile-onboarding/contracts
bash scripts/contracts/verify-generated.sh
```

`npm run check` alone does not satisfy the regeneration gate.

## Runtime wire validation

Generated JSON Schema is the runtime structural authority for validating untrusted
wire payloads in Rust (`jsonschema`) and web (AJV 2020) consumers. Fixture
examples under `fixtures/v1/` are validated against those schemas through the
Phase 4 consumer suites. Schema validation covers structural contract shape only.

## Static TypeScript representation

The web contract boundary validates payloads at runtime before returning bounded
parser results. Some broad wire payload aliases may remain
`Record<string, unknown>` after successful runtime validation in Phase 4. Generated
OpenAPI remains committed as SDK, documentation, and future-client input; Phase 4
does not claim TypeScript model code generation from OpenAPI or JSON Schema.
Hand-maintained TypeScript definitions must not become a competing canonical
contract source.

The application remains responsible for invariants that TypeSpec cannot fully
express, including BCP 47 canonicalization, NFC normalization, unordered target
language uniqueness, native/target separation, operation ownership and expiry,
payload-hash equality on replay, timing-anchor verification, the rule that a
timing anchor exists only for assigned experiment delivery, experiment
eligibility, aggregate body-size limits, and
`TS-ScreenDocument-accountBindingId-currentProfile-match` (when `currentProfile`
is present, top-level and nested `accountBindingId` must be equal). The
fixture `screen-document/application-negative/account-binding-current-profile-mismatch.json`
is schema-valid and correctly classified as application-negative.
Runtime/domain rejection is owned by T124 and its `screen_document_*`
regression task. The interface must reject JWTs
over 16 KiB, profile-mutation bodies over 64 KiB, event envelopes over 16 KiB,
and `ScreenDocument` values over 256 KiB before expensive processing. The
schema bounds extension count, variants, copy, and localization arguments;
application decoding must also enforce the aggregate document limit and a
shallow nesting/depth limit.

`ScreenDocument` is deliberately semantic. It contains a closed catalogue of
required components and actions, known optional components, and structurally
bounded text-only extensions negotiated through client capabilities. Extension
component/version/variant tuples remain forward-compatible so old clients can
skip unsupported optional content, but their envelope cannot carry actions,
opaque data, HTML, script, URLs, CSS, coordinates, or a pixel-level layout
program.

Every required section carries a typed fallback whose component type, variant,
and actions can be supported independently of the primary. Learning-language
selection uses `language_role_selector` / `guided` as primary and
`learning_language_selector_fallback` / `default` as the baseline fallback;
the compact guided fallback reuses that same baseline learning selector. The
baseline v1 capability set can therefore render learning-language selection
without supporting `language_role_selector` / `guided`.

Identity resolution precedes every protected operation. Conflicting external
identity mappings return HTTP 409 `account_access_unavailable`. That result is
part of `ApiError`, every protected operation's 409 union, and
`SynchronizationFailureCode`. Its context never contains issuer, external
subject, competing `ProductUser` identifiers, or other mapping details. An
unchanged automatic retry does not resolve the conflict; operator resolution
outside this feature is required. Endpoint-specific 409 unions keep it distinct
from `operation_identifier_reused`, `event_identifier_reused`, and
`language_set_version_conflict`.

Resolving a document preauthorizes the request's client-generated `operationId`
for the authenticated internal `ProductUserId`, server-generated onboarding
session, returned document, and server-issued operation expiry before the
document is returned. The issued document carries the server-resolved
`AccountBindingId` for client partitioning; mutation requests never accept a
client-supplied binding as authority. Retrying resolution with the same
operation ID and capabilities returns the same logical resolution outcome and,
when successful, the same authorization. Reusing that ID with changed
capabilities returns `operation_identifier_reused`. A compatibility failure
returns server-generated identifiers for safe-fallback reporting but authorizes
no mutation and issues no public binding. The operation ID is not an external
identity and cannot be rebound by a later account.

Mutation result precedence is part of v1 semantics: authenticate and verify
account ownership first; at or after the server-issued operation expiry return
`operation_expired`; before expiry, replay an exact known payload's original
logical result, reject changed-payload reuse with
`operation_identifier_reused`, and only then validate a first use and its
observed `LanguageSet` version. Accepted and unchanged saves use the typed 200
result; business validation uses typed 422 errors and is never duplicated as a
200 result. Event-ID retries follow the same canonical payload rule and use
`event_identifier_reused` for changed reuse.

The platform field is provider-neutral (`web`, `android`, or `ios`) so future
consumers do not require a breaking envelope change. Web remains the only UI
implementation in this feature.

Fixtures added under `fixtures/v1/` must be validated against the emitted JSON
Schema and exercised against the HTTP implementation. A fixture is not an
alternate contract source.
