# Authenticated language profile onboarding contracts

This TypeSpec project is the canonical external wire-contract source for API v1,
`ScreenDocument`, language-profile mutations, onboarding events, ingestion
results, and typed errors. The service uses provider-neutral bearer
authentication; identity-provider token details are intentionally outside the
wire contract. The only user identifier exposed here is the product-owned
`ProductUserId`.

Run `npm ci` followed by `npm run generate` to produce OpenAPI 3.1 and JSON
Schema artifacts under `generated/openapi/` and `generated/json-schema/`.
Those files, SDK inputs, and derived documentation are generated artifacts: do
not edit them manually. Commit the complete generated trees; they are not Git-
ignored. Run `npm run check` for a compiler-only validation with warnings
treated as errors.

## Generated-artifact reproducibility gate

Future CI MUST perform the equivalent of this procedure and fail on any
unexplained drift or nondeterminism. Do not create the workflow in this planning
revision; document and keep the committed baseline honest.

```bash
CONTRACTS=specs/001-language-profile-onboarding/contracts
GENERATED="$CONTRACTS/generated"

# 1. Remove the generated output directory.
rm -rf "$GENERATED"

# 2. Regenerate from the lockfile and pinned configuration.
npm ci --prefix "$CONTRACTS"
npm run generate --prefix "$CONTRACTS"

# 3. Fail when tracked generated files changed or were deleted.
git diff --exit-code -- "$GENERATED"

# 4. Fail when any unexpected untracked generated file appears.
test -z "$(git ls-files --others --exclude-standard -- "$GENERATED")"

# 5. Generate a second time in a clean temporary project copy and compare
#    relative file paths and byte hashes with the regenerated baseline.
TMP_CONTRACTS="$(mktemp -d)"
rsync -a --exclude node_modules --exclude generated "$CONTRACTS/" "$TMP_CONTRACTS/"
npm ci --prefix "$TMP_CONTRACTS"
npm run generate --prefix "$TMP_CONTRACTS"
# Compare relative paths and SHA-256 hashes under
# "$TMP_CONTRACTS/generated/openapi" and ".../json-schema"
# against "$GENERATED/openapi" and "$GENERATED/json-schema".
# Fail on any path or hash mismatch, then remove "$TMP_CONTRACTS".
```

`npm run check` is compiler-only; it does not satisfy the regeneration gate.

The application remains responsible for invariants that TypeSpec cannot fully
express, including BCP 47 canonicalization, NFC normalization, unordered target
language uniqueness, native/target separation, operation ownership and expiry,
payload-hash equality on replay, timing-anchor verification, the rule that a
timing anchor exists only for assigned experiment delivery, experiment
eligibility, and aggregate body-size limits. The interface must reject JWTs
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
for the authenticated `ProductUserId`, server-generated onboarding session,
returned document, and server-issued operation expiry before the document is
returned. Retrying resolution with the same operation ID and capabilities
returns the same logical resolution outcome and, when successful, the same
authorization. Reusing that ID with changed capabilities returns
`operation_identifier_reused`. A compatibility failure returns server-generated
identifiers for safe-fallback reporting but authorizes no mutation. The
operation ID is not an external identity and cannot be rebound by a later
account.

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
