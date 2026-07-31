# Security policy

## Purpose

Operationalize already-accepted security, privacy, and trust-boundary criteria
for agent implementation and review. This file does not introduce new security
architecture decisions.

## Scope

Applies when a task touches authentication, authorization, identity mapping,
digests/signatures, secrets handling, permissions, retention/deletion, network
trust, or security test doubles.

## Normative rules

### RV-SEC-001 — Authentication and authorization fail closed

AuthN/AuthZ decisions MUST fail closed when required trust data, policy input,
or verification material is missing, stale, ambiguous, or unavailable.

**Evidence**: Code paths and tests for unavailable/invalid cases return deny /
typed unavailable errors, not allow.
**Blocking**: yes → `changes_required`.

### RV-SEC-002 — No heuristic invention of security-sensitive values

Security-sensitive identifiers, bindings, consent/access outcomes, digests, or
keys MUST NOT be invented, guessed, recovered heuristically, or accepted from
untrusted client input as authority.

**Evidence**: Diff shows server/authoritative issuance or explicit reject; no
client-supplied authority.
**Blocking**: yes → `changes_required`.

### RV-SEC-003 — No secrets in logs or reports

Secrets, tokens, raw credentials, private keys, and sensitive payloads MUST NOT
appear in logs, implementation reports, review results, or committed fixtures
beyond approved redacted/synthetic test material.

**Evidence**: Command outputs and reports free of secret material; redaction on
error paths.
**Blocking**: yes → `critical` finding / `changes_required`.

### RV-SEC-004 — Least privilege

New roles, credentials, filesystem permissions, and capability grants MUST follow
least privilege already defined for module/schema ownership.

**Evidence**: Grants limited to owning schema/objects; reviewer check recorded.
**Blocking**: yes → `changes_required`.

### RV-SEC-005 — Reviewer checks trust boundaries

The reviewer MUST verify that trust boundaries named by accepted ADRs (token
verification, provider ports, offline partition keys vs authorization, etc.)
remain intact.

**Evidence**: Findings or explicit summary confirmation for security-touching
tasks.
**Blocking**: yes → `changes_required`.

### RV-SEC-006 — Production network transport follows existing policy

Outbound production network calls MUST honor existing policy for allowlisted
endpoints, TLS verification, timeouts, response size limits, and redirect
behavior (for example certificate fetch rules in ADR-0004).

**Evidence**: Client configuration and tests; no open redirect following for
trust material.
**Blocking**: yes → `changes_required`.

### RV-SEC-007 — Cryptographic operations use existing ports/abstractions

Digest, HMAC, JWT/JWS, and related operations MUST go through the repository's
existing purpose-separated abstractions/ports rather than ad-hoc crypto in
unrelated layers.

**Evidence**: Call sites use the designated modules/ports.
**Blocking**: yes → `changes_required`.

### RV-SEC-008 — Key ID, rotation, and unknown-key behavior are defined

Code that verifies keyed material MUST define key ID selection, rotation
acceptance, and unknown-key behavior consistently with accepted ADRs and must
fail closed on unknown/expired trust material as specified.

**Evidence**: Tests for wrong-key, unknown-kid, expired/rotated keys as required
by task.
**Blocking**: yes → `changes_required`.

### RV-SEC-009 — Do not weaken verification

Digest, signature, or token verification MUST NOT be weakened (algorithm
downgrade, leeway without authority, skipping signature checks, accepting
emulator/custom tokens on production listeners, etc.) unless a normative
amendment explicitly requires it.

**Evidence**: Diff review against ADR verification steps.
**Blocking**: yes → `critical`/`high` → `changes_required`.

### RV-SEC-010 — Security test doubles stay out of production feature set

Test-only verifiers, fixed keys, or fake providers MUST NOT be wired into the
production composition feature set or default production configuration.

**Evidence**: Production composition excludes test doubles; cfg/test boundaries
hold.
**Blocking**: yes → `changes_required`.

### RV-SEC-011 — Security-sensitive changes need regression coverage

Changes to auth, identity, digest, retention, or permissions REQUIRE regression
tests mapped to the affected failure modes.

**Evidence**: Test commands and `requirement_mapping`.
**Blocking**: yes → `changes_required`.

### RV-SEC-012 — Sensitive context excluded from error surfaces

Provider-neutral error/context objects MUST NOT expose issuer, external subject,
competing internal identifiers, or other mapping details where normative sources
forbid them.

**Evidence**: Tests/fixtures for redacted conflict errors when touched.
**Blocking**: yes → `changes_required`.

## Blocking conditions

- Fail-open authz/authn on missing trust data
- Secret leakage into logs, reports, or commits
- Weakened signature/digest/token verification
- Production wiring of security test doubles

## Relationship to existing sources

- Constitution IX: security, privacy, child safety (adult-only product still
  requires explicit authz, export, deletion, and least privilege)
- ADR-0004: Firebase trust boundary and network/key rules
- ADR-0005: timing-anchor crypto purpose separation
- ADR-0007: AccountBindingId is not an authorization bearer
- ADR-0002: policy provisioning fail-closed behavior

## Non-goals

- Choosing a new identity provider or crypto algorithm family
- Implementing registration/consent/age administration owned elsewhere
- Defining Ansible secret distribution mechanics beyond “do not commit secrets”
