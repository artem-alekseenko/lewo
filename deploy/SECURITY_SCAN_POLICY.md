# Security scan policy

This document is the fail-closed policy for repository and image secret
scanning implemented by `deploy/scripts/secret-scan.sh` (T302, FR-SEC-005,
ADR-0006) and for final-image vulnerability scanning implemented by
`deploy/scripts/image-vuln-scan.sh` (T304, ADR-0006, quickstart Acceptance
Record). The first machine-readable JSON fence is the secret-scan
allowlist. The second fence is the image-vulnerability severity and
exception policy.

Secrets are mounted or injected at runtime by Ansible and are excluded from
build arguments, image layers, Compose defaults, logs, and repository files
(ADR-0006). Logs, traces, events, errors, and scan evidence MUST exclude
bearer tokens, raw external subjects, trust material, private keys, and
other secret values (FR-SEC-005).

## Scope

The secret scan covers both of the following. Either scan missing is a
failure; a clean repository does not waive the image scan.

1. **Repository** — the current working tree of this application repository.
   Generated and dependency directories listed in the machine-readable block
   are skipped. The Git object database is not scanned.
2. **Image** — the local application image
   `lewo-language-profile-onboarding:local` (override `LEWO_APP_IMAGE`),
   produced by `docker compose build app`. Image config environment is never
   printed.

Host secret files, Docker sockets, and operator `.env` files are not scan
inputs and MUST NOT be mounted into the scanner.

## Fail policy

The scan **fails closed** when any of the following is true:

- `docker`, `python3`, this policy file, or the evaluator helper is missing
- the application image is missing or cannot be saved for scanning
- the scanner binary/image is missing, or the scanner image is not
  digest-pinned (`name@sha256:<64 lowercase hex>`)
- scanner output is missing, not JSON, missing Results, or otherwise unusable
- **any detected secret remains after applying the reviewed exceptions below**

Detected secrets fail the scan regardless of scanner severity. There is no
pass-on-LOW, pass-on-INFO, or “advisory only” mode. Raw scanner success is
not the pass criterion while reviewed exceptions exist: exceptions are
applied by `deploy/scripts/secret_scan.py` against this policy.

A missing scanner, missing image, or invalid report MUST NOT be treated as a
clean tree. Findings are never invented.

## Redaction

Evidence under `artifacts/security/secret-scan/` records rule ID, path, and
line only. Match text, file snippets, private-key bodies, tokens, and image
`Config.Env` MUST NOT appear in logs, stderr summaries, or published
evidence.

## Scanner

Prefer a local `trivy` binary. Otherwise run the digest-pinned image:

`aquasec/trivy:0.76.2@sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb`

Secret scanning uses `--scanners secret` only (vulnerability scanning is
`deploy/scripts/image-vuln-scan.sh`). Local Trivy is invoked with a sanitized environment
containing only PATH and dedicated temporary HOME/TMPDIR/cache paths. The
scanner container runs as the invoking user, uses a tmpfs cache, and does
not receive host secret environment.

## Reviewed exceptions

The JSON block is the only allowlist. Every exception MUST be path-scoped
(or `path_prefix` `"*"` only for the documented public Firebase web
identifier case), MUST name `rule_ids`, MUST name `targets`
(`repository` and/or `image`), and MUST include a reason. Remove an
exception when the fixture or inlined public identifier is gone. Do not
add production runtime secrets, HMAC material, or database passwords.

```json
{
  "schema_version": 1,
  "skip_paths": [
    ".git",
    "node_modules",
    "web/node_modules",
    "web/dist",
    "web/test-results",
    "backend/target",
    "backend/dependency-probes/target",
    "backend/dependency-probes/target-regression",
    "agent-orchestration/node_modules",
    "agent-orchestration/dist",
    "artifacts",
    "__pycache__"
  ],
  "exceptions": [
    {
      "path_prefix": "backend/dependency-probes/fixtures/jwt/",
      "targets": ["repository"],
      "rule_ids": ["private-key"],
      "reason": "Phase 2 JWT RS256 probe fixture key; not production key material"
    },
    {
      "path_prefix": "backend/dependency-probes/src/bin/jwt_rs256.rs",
      "targets": ["repository"],
      "rule_ids": ["private-key"],
      "reason": "Dummy EC PEM used only to prove jsonwebtoken rejects non-RSA material"
    },
    {
      "path_prefix": "agent-orchestration/test/",
      "targets": ["repository"],
      "rule_ids": ["private-key"],
      "reason": "Synthetic PEM/OpenSSH sentinels in unit tests; not production key material"
    },
    {
      "path_prefix": "*",
      "targets": ["image"],
      "rule_ids": ["google-api-key", "gcp-api-key"],
      "reason": "Application image may inline the public Firebase web API key (FR-AUTH-011). Other secret classes in the image still fail."
    }
  ]
}
```

## Image vulnerability scan

The vulnerability scan covers the local application image
`lewo-language-profile-onboarding:local` (override `LEWO_APP_IMAGE`),
produced by `docker compose build app`. It records that image's immutable
content digest (`sha256:<64 lowercase hex>`) to
`artifacts/security/image-digest.txt` and binds the same digest into
redacted evidence under `artifacts/security/image-vuln-scan/`. Digests are
never invented, padded, or read from untrusted files. Image config
environment is never printed.

Host secret files, Docker sockets, and operator `.env` files are not scan
inputs and MUST NOT be mounted into the scanner.

### Fail policy

The scan **fails closed** when any of the following is true:

- `docker`, `python3`, this policy file, or the evaluator helper is missing
- the application image is missing, is not numeric non-root `65532:65532`,
  or does not expose an immutable `sha256` image id
- the scanner binary/image is missing, or the scanner image is not
  digest-pinned (`name@sha256:<64 lowercase hex>`)
- scanner output is missing, not JSON, missing Results, or otherwise unusable
- **any finding at a `fail_severities` level remains after applying the
  reviewed exceptions below**

Raw scanner success is not the pass criterion: exceptions and severity
thresholds are applied by `deploy/scripts/image_vuln_scan.py` against this
policy. A missing scanner, missing image, invalid digest, or invalid
report MUST NOT be treated as a clean image. Findings are never invented.

`MEDIUM` and `LOW` findings are recorded in evidence and do not fail the
gate unless a later reviewed policy change adds them to `fail_severities`.
Missing or unparseable severity is not a pass; it is an unusable report.
`UNKNOWN` is a fail-closed severity.

### Redaction

Evidence under `artifacts/security/image-vuln-scan/` records vulnerability
id, package, installed version, severity, target, allowlist status, and
the immutable image digest. Match text, file snippets, advisory bodies,
private-key material, tokens, and image `Config.Env` MUST NOT appear in
logs, stderr summaries, or published evidence.

### Scanner

Prefer a local `trivy` binary. Otherwise run the digest-pinned image:

`aquasec/trivy:0.76.2@sha256:8f6bb947dbc528902e11f2f5be52f7b519f6a39d5d148f41166f2040499768fb`

Vulnerability scanning uses `--scanners vuln` only (secret scanning is
`deploy/scripts/secret-scan.sh`). The application image is saved to a tar
and scanned without a container-runtime socket mount. Local Trivy is
invoked with a sanitized environment containing only PATH and dedicated
temporary HOME/TMPDIR/cache paths. The scanner container runs as the
invoking user, uses a tmpfs cache, and does not receive host secret
environment.

### Reviewed exceptions

The JSON block is the only allowlist. Every exception MUST name
`vulnerability_id`, `pkg_name`, and `installed_version` (no wildcards),
and MUST include a reason. Remove an exception when the package/version
is upgraded or the finding is gone. Do not add blanket CVE wildcards.

```json
{
  "schema_version": 1,
  "scan": "image-vulnerability",
  "fail_severities": ["CRITICAL", "HIGH", "UNKNOWN"],
  "exceptions": [
    {
      "vulnerability_id": "CVE-2026-107494",
      "pkg_name": "libssl3t64",
      "installed_version": "3.5.9-1~deb13u1",
      "reason": "Distroless base package, Debian fix_deferred. OpenSSL QUIC DoS; no application binary links libssl and the image serves no QUIC."
    },
    {
      "vulnerability_id": "CVE-2026-124709",
      "pkg_name": "libssl3t64",
      "installed_version": "3.5.9-1~deb13u1",
      "reason": "Distroless base package, Debian fix_deferred. OpenSSL QUIC stream leak; no application binary links libssl and the image serves no QUIC."
    },
    {
      "vulnerability_id": "CVE-2026-121758",
      "pkg_name": "libc6",
      "installed_version": "2.41-12+deb13u5",
      "reason": "Distroless base package without a Debian fix. glibc iconv ISO-2022-CN-EXT conversion; application binaries do not call iconv."
    },
    {
      "vulnerability_id": "CVE-2026-124024",
      "pkg_name": "libc6",
      "installed_version": "2.41-12+deb13u5",
      "reason": "Distroless base package without a Debian fix. glibc iconv IBM1390/IBM1399 conversion; application binaries do not call iconv."
    }
  ]
}
```
