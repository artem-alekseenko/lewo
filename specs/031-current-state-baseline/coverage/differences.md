# Differences between old text and code

Each entry records a disagreement between an old specification and the code found while writing a module. The module states the code
behaviour and points here; the entry does not choose. The owner writes the answer; the answer is applied afterwards.

## D-001 Unknown `kid` after the scheduled certificate refresh

- **Old text**: `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md`, section on signing
  certificates: "It uses only a fresh set. An unknown `kid` while the set is fresh is invalid and does not trigger a refresh storm. If
  the set expires and a bounded refresh fails, protected requests fail closed with provider-neutral `authentication_unavailable`."
- **Code**: `backend/crates/identity_access/src/infrastructure/firebase/certificate_cache.rs` gives each set a scheduled refresh time
  before its hard expiry. Before that time an unknown `kid` is `invalid_token` without a request. From that time on, until hard expiry, a
  request starts a single-flight refresh; when it fails, a known `kid` stays usable and an unknown `kid` is `Unavailable`, mapped to HTTP
  503 `authentication_unavailable`, with further attempts suppressed for 60 seconds. Tests in
  `backend/crates/lewo_tests/tests/auth_jwt_trust_matrix.rs`: `auth_known_kid_at_refresh_boundary_survives_failed_proactive_refresh`,
  `auth_unknown_kid_at_refresh_boundary_with_failed_refresh_is_unavailable`,
  `auth_failed_unknown_kid_refresh_maps_to_authentication_unavailable` (3,240 seconds into a 3,600-second lifetime).
- **Module**: IDA-005 in `docs/specification/identity-and-access.md` describes the code behaviour.
- **Proposal**: keep the code behaviour. Between the scheduled refresh and hard expiry the set may be about to be replaced, so an unknown
  `kid` may be a new valid key; answering `authentication_unavailable` avoids rejecting a valid credential as invalid, and the 60-second
  suppression prevents a refresh storm. IDA-005 then stays as written and the ADR-0004 row becomes `replaced`.
- **Owner answer**:
