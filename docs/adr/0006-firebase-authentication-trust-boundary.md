# ADR 0006: Firebase Authentication Trust Boundary

- **Old path**: `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md` (ADR 0004 of feature 001)
- **Status**: Accepted. The code differs for an unknown `kid` between the scheduled certificate refresh and hard expiry (IDA-005); the
  owner accepted that difference on 2026-12-26 as D-001 in `specs/031-current-state-baseline/coverage/differences.md`. Requirement identifiers below
  are those of feature 001.
- **Date**: 2026-07-19
- **Decision owners**: Security and backend architecture
- **Related requirements**: FR-AUTH-001 through FR-AUTH-011, FR-SEC-001 through
  FR-SEC-005, FR-SEC-008, FM-AUTH-001 through FM-AUTH-008, FM-DEPENDENCY-001,
  RISK-001, RISK-002, RISK-019, RISK-020

## Context and evidence

Every protected request must verify one externally issued JWT, distinguish missing,
expired, and invalid credentials, and map the verified exact issuer-subject principal to
an internal product-generated identity. Authentication contracts must remain
provider-neutral, while the technical plan is required to evaluate Firebase Authentication
as the preferred initial provider.

Firebase issues signed ID tokens with project-specific issuer and audience and publishes
the signing certificates at a fixed Google endpoint. Its official Admin SDKs do not
include Rust, while Firebase documents the token-validation rules needed for verification
by another server runtime. Introducing a sidecar solely to call another language's Admin
SDK would add a process and failure boundary without changing the trust decision.

The product is expected to have approximately 1,000 first-year users. The specification
does not require immediate provider-side revocation detection on every request. It does
require local disabled/deleted enforcement, reliable internal access and consent policy,
and fail-closed behavior when trust data is unavailable.

## Decision

Select Firebase Authentication as the initial external identity provider, behind a
provider-neutral application port named `ExternalTokenVerifier`. Implement a Firebase
adapter in the Rust backend using `jsonwebtoken` 10.4.0 with default features disabled
and its Rust-crypto/PEM support, plus `reqwest` 0.13.4 with Rustls and JSON support for the
fixed signing-certificate endpoint. Versions and transitive dependencies are pinned in
`Cargo.lock` and checked by dependency vulnerability and license policy in CI.

The adapter returns a provider-neutral verified principal containing exact issuer,
subject, authentication time, issued time, and an allowlisted set of trusted claims. It
does not expose Firebase structs to domain or public contract code. Firebase UID is the
JWT subject and only participates in the exact issuer-subject
`ExternalIdentityMapping`; it is never `ProductUserId`, an owner key, an experiment key,
or a product entity identifier.

### Token verification

The HTTP boundary accepts exactly one bearer value no larger than 16 KiB and performs
bounded JWT decoding. Verification then:

1. requires `alg` to be exactly `RS256` and a non-empty `kid`;
2. resolves `kid` only against keys fetched from the configured fixed Google certificate
   endpoint
   `https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com`;
3. ignores and never follows token-controlled `jku`, `x5u`, or other key-location fields;
4. validates the signature before using claims to classify the request;
5. requires `aud` to equal the one configured Firebase project ID string and `iss` to
   equal `https://securetoken.google.com/<project-id>` exactly;
6. requires a present, non-empty `sub` no longer than 128 characters;
7. requires integral `exp`, `iat`, and `auth_time`, rejects expiry by server time, rejects
   `iat` or `auth_time` in the future, and enforces an optional integral `nbf`; and
8. starts with zero clock leeway. Any later leeway requires measured clock-error evidence
   and a security review.

Missing bearer credentials return `authentication_required`. A token whose authenticated
signature and trust claims are valid but whose `exp` has passed returns `token_expired`.
Malformed, wrong-algorithm, wrong-project, wrong-issuer, unknown-key, or otherwise invalid
tokens return `invalid_token`. Firebase emulator and custom tokens are not accepted on a
production listener.

Signing certificates are fetched through a client with TLS verification and no redirect.
It caps the response at 256 KiB, the set at 16 certificates, each PEM at 16 KiB, connection
time at two seconds, and total request time at five seconds. Cache lifetime follows
authenticated HTTP cache headers (`max-age` adjusted by `Age`) and is capped at 24 hours.
The service prefetches keys before readiness and begins a single-flight refresh with ±10%
jitter when the greater of five minutes or 10% of lifetime remains, capped at 30 minutes.
It uses only a fresh set. An unknown `kid` while the set is fresh is invalid and does not
trigger a refresh storm. If the set expires and a bounded refresh fails, protected
requests fail closed with provider-neutral
`authentication_unavailable` rather than misclassifying valid credentials. Readiness
reflects the absence of usable trust keys.

### Revocation and account policy

Local signature verification does not immediately observe Firebase refresh-token
revocation or provider-side user disablement. For the first release, accept this bounded
lag through the ID token's normal expiry, approximately one hour, as a documented security
risk. Do not call Firebase on every request. Every authenticated request still evaluates
the internal `identity_access` lifecycle, product-access, and required-consent state, so
local disabled or deleted status is immediate and independent of Firebase availability.

Immediate provider-side revocation is not an approved requirement for this feature. If a
later threat assessment requires it, add a provider-neutral `ExternalSessionStateChecker`
with bounded caching and explicit outage behavior under a separate ADR; do not change
`ProductUserId` or public contracts.

### Adult eligibility and claims

Firebase UID and ordinary Firebase identity claims are not accepted as proof of adulthood.
Initial experiment eligibility uses confirmed internal persisted age evidence collected by
the registration/policy flow. The verifier may expose a future privileged, versioned,
allowlisted adult-evidence claim through a separate adapter, but missing or conflicting
evidence disables assignment and emits an audit signal. Product access and required
consent always come from internal persisted policy and fail closed; adult uncertainty
returns guided onboarding without assignment.

### Pre-authentication abuse boundary

The Axum application accepts traffic only from one Ansible-managed trusted reverse proxy.
It derives an abuse scope from the socket peer or a forwarded address only when the peer
is in the configured proxy allowlist. The proxy strips client forwarding headers and sets
exactly one RFC 7239 `Forwarded` `for=` IP. The app rejects multiple, obfuscated, or
malformed values, ignores `X-Forwarded-For`, and otherwise uses the socket address. IPv4
uses a `/32` scope and IPv6 a `/64` scope. The scope is HMACed with a process-local secret;
only the digest is held in the bounded limiter, and raw addresses are never persisted,
logged, traced, or used as metric labels. Entries
idle for 10 minutes are evicted; maps are capped at 10,000 pre-auth scopes and 5,000
authenticated users. A previously unseen key is rejected with typed 429 when its map is
full.

Use `governor` 0.10.4 through Tower middleware with GCRA semantics and a maximum burst
equal to each one-minute quota: 120 pre-authentication requests per scope, then after
authentication 60 reads, 10 mutations, and 60 event submissions per `ProductUser` per
minute. The in-memory limiter is sufficient for one application replica. A second replica
would multiply effective quotas and therefore requires a reviewed centralized ingress
limit or a new ADR; Redis is not introduced for the first release. A process restart
clears the in-memory buckets and can grant one fresh burst. That bounded reset is accepted
for the single-replica workload and is covered by reverse-proxy connection/body limits
and restart-rate monitoring; a demonstrated abuse problem moves enforcement to ingress.

## Dependency rationale

`jsonwebtoken` implements strict RS256 verification without an unofficial Firebase domain
SDK, and disabling default features narrows cryptographic dependencies. `reqwest` with
Rustls supplies bounded HTTPS certificate retrieval without native OpenSSL coupling.
`governor` supplies reviewed GCRA behavior rather than a custom security limiter. These
libraries remain infrastructure concerns behind provider-neutral ports. Their locked
dependency graphs are scanned, and the passively maintained status of JWT libraries is
part of every scheduled dependency review.

## Alternatives considered

- **Firebase UID as the product identity**: rejected because provider migration or
  identity linking would migrate every product entity and violate FR-AUTH-004.
- **An unofficial Firebase Rust SDK**: rejected because no required behavior exceeds the
  documented JWT verification protocol and the additional wrapper does not reduce the
  trust surface.
- **An Admin SDK sidecar in another language**: rejected because it adds a deployable and
  network availability boundary only to perform local signature verification.
- **Provider lookup on every request**: rejected for the first release because it makes
  Firebase availability part of every product operation and no immediate-revocation
  requirement justifies that cost. The accepted lag is explicit above.
- **Trusting Firebase claims for product access, consent, or age by default**: rejected
  because CL-004 assigns access and consent to internal policy and ordinary claims do not
  establish adult evidence.
- **Persisting raw network addresses for rate limiting**: rejected because the requirement
  prohibits it and a keyed ephemeral scope is sufficient at one-replica scale.
- **Redis-backed rate limiting**: rejected because the deployment has one application
  replica and no measured cross-replica requirement.

## Consequences

- Firebase is replaceable without changing canonical product identifiers, domain rules,
  or public bearer-auth contracts.
- Key-fetch outage affects only the period after all cached keys expire; it fails closed
  with a retryable typed dependency result.
- Provider-side revocation can lag until token expiry, while local access and deletion
  decisions remain immediate.
- The trusted-proxy allowlist and clock synchronization are security configuration, not
  convenience settings.
- Authentication adds no database write until signature verification and access/consent
  precedence have succeeded.

## Risks and mitigations

- **Algorithm or key-confusion attack**: exact RS256, fixed issuer/audience, fixed key
  endpoint, ignored token URLs, and bounded parsing are negative-tested.
- **Unknown-key refresh storm**: fresh-cache unknown IDs reject immediately; refresh is
  early, jittered, and single-flight.
- **Stale or unavailable trust keys**: use only fresh keys, prefetch for readiness, and
  return `authentication_unavailable` after refresh failure.
- **Token replay or delayed provider revocation**: short token expiry, TLS, strict audience,
  local account checks on every request, no bearer logging, and explicit acceptance of the
  bounded lag. A security incident can disable the internal account immediately.
- **Identity rebinding**: exact issuer-subject uniqueness, product-generated user IDs, and
  180-day deleted-identity digests prevent linkage to retained old product data.
- **Identity-mapping conflict**: conflicting external mappings that prevent safe account
  resolution return HTTP 409 `account_access_unavailable` without issuer, subject, or
  competing ProductUser details; an unchanged automatic retry does not resolve the
  conflict; operator resolution remains outside this feature.
- **Claim conflict or unsafe experiment admission**: internal confirmed-adult evidence is
  authoritative initially; any missing or conflict path produces guided delivery with no
  assignment or exposure.
- **Forwarded-header spoofing**: forwarded addresses are accepted only from the exact
  configured proxy peer; direct public access to the application port is blocked.
- **Restart resets limiter buckets**: restart alerts and proxy connection limits bound the
  extra burst; repeated abuse or multiple replicas trigger an ingress-limiter decision.
- **Sensitive observability**: tokens, certificate material, raw subjects, raw IPs, and
  claim bodies are excluded; signals use bounded error classes and correlation IDs.

## Constitutional compliance

This decision implements Principles V, IX, X, XI, XII, and XIV. Authentication is behind
a provider-neutral boundary, trust and privacy controls are explicit, failures are
observable without high-cardinality metric labels, dependencies are bounded, and no new
service or cache platform is introduced. The external provider, cryptographic trust,
revocation acceptance, pre-authentication abuse boundary, and dependency choices are
recorded here as required by Principle XIV.

## Reversal and migration

To replace Firebase, implement another `ExternalTokenVerifier`, configure its exact
issuer/audience/key policy, and allow a controlled identity-linking flow to add the new
issuer-subject mapping to the existing `ProductUserId`. During transition, both adapters
may verify their own disjoint configured issuers; a verifier never accepts another
provider's keys. After mapping reconciliation and an audit window, Firebase verification
is disabled and its secrets removed. Rollback re-enables the prior adapter without data
migration because product entities retain `ProductUserId`.

If immediate revocation checking is introduced, deploy it behind the separate session
state port in shadow mode, compare bounded outcomes, then enforce it after its outage and
latency behavior pass fault tests. Removing it restores local-expiry semantics without
changing identity mappings.
