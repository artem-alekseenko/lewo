# jsonwebtoken Dependency Gate

## Current decision for 009-ci-repair

**Selected version: `jsonwebtoken` 12.0.0** with `default-features = false`,
`rust_crypto`, and `use_pem`.

The RustCrypto backend now resolves `rsa 0.10.0` and `crypto-bigint 0.7.11`.
The former exception for `RUSTSEC-2023-0071` is removed from both advisory
policies. The locked `jwt_rs256` probe passed with the new pin, including the
RS256 PEM and X.509 paths, claim validation, and malformed-input cases. HS256
callers handle the fallible key constructors without changing the algorithms.

## Historical decision for 10.4.0

**Feature**: `001-language-profile-onboarding`
**Task**: T017 / T018
**Date**: 2026-07-20 (updated)
**Status**: **Accepted — jsonwebtoken 10.4.0** (with documented advisory exception)

## Candidate

| Item | Value |
|------|-------|
| Crate | `jsonwebtoken` |
| Version | **=10.4.0** (exact requirement) |
| Features | `default-features = false`, `rust_crypto`, `use_pem` |
| License | MIT |
| Repository | https://github.com/Keats/jsonwebtoken |
| Homepage | https://github.com/Keats/jsonwebtoken |
| docs.rs | https://docs.rs/jsonwebtoken/10.4.0 |
| rust-version (crate metadata) | 1.88.0 |

## Functional probe

```bash
cargo run --locked \
  --manifest-path backend/dependency-probes/Cargo.toml \
  --bin jwt_rs256
```

| Case | Result |
|------|--------|
| PEM + X.509 certificate key material load | pass |
| RS256 verification (SPKI public PEM) | pass |
| RS256 verification (X.509 CERTIFICATE PEM) | pass |
| Issuer / audience / expired / `nbf` / wrong alg | pass |
| Malformed / invalid base64 / invalid JSON / oversized without panic | pass |
| Unsupported / non-RSA key material rejected | pass |

Overall functional: `jwt_rs256: PASS`

## Maintenance / security commands

Tool versions used for this gate record:

| Tool | Version |
|------|---------|
| `cargo-audit` | 0.22.2 (`cargo audit --version` → `cargo-audit-audit 0.22.2`) |
| `cargo-deny` | 0.20.2 |
| `cargo info` | Cargo 1.97.1 built-in |

Exact commands:

```bash
cargo info jsonwebtoken@10.4.0

cargo audit \
  --file backend/dependency-probes/Cargo.lock

cargo deny \
  --config backend/dependency-probes/deny.toml \
  --manifest-path backend/dependency-probes/Cargo.toml \
  check advisories licenses
```

Named deny config loaded: `backend/dependency-probes/deny.toml` (via `--config`).

### `cargo info` maintenance evidence

- Version **10.4.0** is published on crates.io (not yanked in this gate run).
- License **MIT**.
- Active repository URL: `https://github.com/Keats/jsonwebtoken`.
- Feature set includes `rust_crypto` and `use_pem` as required by research/ADR-0004.

### Advisory result (`cargo audit`)

`cargo audit --file backend/dependency-probes/Cargo.lock` reported:

- **1 vulnerability**: `RUSTSEC-2023-0071` — Marvin Attack timing sidechannel in transitive
  dependency `rsa 0.9.10` (via `jsonwebtoken 10.4.0`).
- Severity: 5.9 (medium).
- Solution: **no fixed upgrade available** at gate time.
- Exit status: non-zero (vulnerability found).

No other vulnerabilities were reported in this scan.

### License + advisories result (`cargo deny`)

Command used (loads the named config explicitly):

```bash
cargo deny \
  --config backend/dependency-probes/deny.toml \
  --manifest-path backend/dependency-probes/Cargo.toml \
  check advisories licenses
```

```text
advisories ok, licenses ok
exit status: 0
```

Confirmation: `--config backend/dependency-probes/deny.toml` was passed; the probe-only
policy (including the `RUSTSEC-2023-0071` ignore) was applied. The exception is not
broadened beyond this standalone probe policy.

`deny.toml` explicitly allows transitive licenses required by the probe graph
(`MIT`, `MIT-0`, `Apache-2.0`, `CDLA-Permissive-2.0`, …) and records the advisory
exception below.

**Note:** raw `cargo audit` remains non-zero and is **not** presented as passing; deny
acceptance of the documented exception is separate evidence.

### Accepted advisory exception

| ID | Crate | Decision |
|----|-------|----------|
| `RUSTSEC-2023-0071` | `rsa 0.9.10` (via `jsonwebtoken 10.4.0`) | **Accepted exception** |

Justification:

1. Research selects `jsonwebtoken` 10.4.0 with `rust_crypto`; no safe jsonwebtoken/rsa
   upgrade closes Marvin at gate time.
2. Production Firebase ID-token verification is a **public-key verify** path; private-key
   operations are not required for request authentication.
3. Probe signing uses **disposable local test keys** only.
4. Track upstream RSA constant-time migration / jsonwebtoken crypto-provider changes;
   re-open this exception when a fixed upgrade exists.
5. Functional RS256/PEM/malformed-input probe success alone is **not** treated as security
   clearance; this advisory review is the security evidence.

Yanked/unmaintained: `jsonwebtoken 10.4.0` was not yanked; `cargo deny` advisories check
passed with the exception above (`yanked = "deny"`, `unmaintained = "workspace"`).

## Production workspace follow-up (T018 / T024)

- **T018** accepts the documented `RUSTSEC-2023-0071` exception as **temporary and narrowly
  scoped**.
- **T024** carries the accepted `jsonwebtoken` **10.4.0** pin into the production workspace
  manifests.
- Ongoing production advisory enforcement belongs to the already-planned dependency
  advisory/security task in `tasks.md`.
- Raw `cargo audit` against the production lockfile remains **expected to report**
  `RUSTSEC-2023-0071` until a safe compatible resolution exists.
- The accepted `cargo-deny` policy in this probe workspace documents and triages the
  exception; it **does not eliminate** the advisory and must not be described as making
  `cargo audit` pass globally.

## Decision

**Selected version: `jsonwebtoken` 10.4.0** with
`default-features = false`, features `["rust_crypto", "use_pem"]`.

No crate replacement. Residual risk from `RUSTSEC-2023-0071` is accepted and tracked as
above.

## Deviations

- Initial `cargo-audit` 0.21.2 could not parse CVSS 4.0 advisories in the RustSec DB; gate
  evidence uses **cargo-audit 0.22.2**.
- `cargo-audit` / `cargo-deny` binaries are local toolchain installs; their build artifacts
  are not committed.
