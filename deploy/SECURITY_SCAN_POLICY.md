# Security scan policy

This document is the fail-closed policy for repository and image secret
scanning implemented by `deploy/scripts/secret-scan.sh` (T302, FR-SEC-005,
ADR-0006). Image vulnerability severity/exception policy is not defined here.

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

`aquasec/trivy:0.67.2@sha256:e2b22eac59c02003d8749f5b8d9bd073b62e30fefaef5b7c8371204e0a4b0c08`

Secret scanning uses `--scanners secret` only (vulnerability scanning is a
later image gate). Local Trivy is invoked with a sanitized environment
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
