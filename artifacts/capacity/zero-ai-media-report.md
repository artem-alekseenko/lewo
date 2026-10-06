# Capacity zero-AI/media evidence

- Task: T319
- Feature: `001-language-profile-onboarding`
- Refs: FR-COST-001, scope controls, plan.md AI and Cost, ADR-0006, quickstart §10
- Recorded at: 2026-10-06T13:17:18Z
- Scale: approximately 1,000 first-year users, 25 concurrent onboarding sessions
- Checker: `deploy/scripts/verify-zero-ai-media.py`
- Python: 3.14.7
- Capacity run: `artifacts/capacity/k6-summary.json` (T317)
- Capacity run SHA-256:
  `1d34e0add52712a1f7e994469db6a6c7bdaeaaf160f3a61d7dbe7330ce7bb44c`
- Cost inputs: `deploy/cost/feature-cost-inputs.yaml`
- Cost inputs SHA-256:
  `a032eddee34c3d669549e2ac942a637ff5b9e68f6bd640e5fe569caa25f7deb7`

This report is the FR-COST-001 zero-AI/media evidence for the language-profile
onboarding slice. It does not measure k6 latency (T317 /
`artifacts/capacity/latency-report.md`) and does not enforce the USD 100/month
infrastructure ceiling (T318 / `artifacts/capacity/cost-report.md`). Combining
latency, cost, and zero-AI reports remains T324.

## Result

| Gate | Required | Measured | Verdict |
| --- | --- | --- | --- |
| Product AI/media dependency | absent | absent | pass |
| Product AI/media provider configuration | absent | absent | pass |
| Capacity-run AI/media metric or recorded invocation | absent | absent | pass |
| Required onboarding k6 metrics present | `onboarding_interactive`, `onboarding_save`, `onboarding_sessions` | present with required measurements | pass |
| Paid per-request AI/media operations | 0 | 0 | pass |
| Paid per-request AI/media cost | USD 0.00 | USD 0.00 | pass |

**Overall: PASS.** The exact checker output was:

```text
verify-zero-ai-media OK: no AI/media dependency or provider configuration; capacity run has no AI/media metric or recorded invocation; paid_per_request_ai_media operations_per_month=0 usd_per_month=USD 0.00
```

## Command

```bash
python3 deploy/scripts/verify-zero-ai-media.py artifacts/capacity/k6-summary.json
```

The same result was obtained with explicit repository and worksheet paths:

```bash
python3 deploy/scripts/verify-zero-ai-media.py artifacts/capacity/k6-summary.json \
  --repo-root . \
  --cost-inputs deploy/cost/feature-cost-inputs.yaml
```

Both invocations exited 0. The checker fails closed when product manifests,
lockfiles, deploy configuration, or application source contain an AI/media
dependency or provider configuration; when the k6 summary is not a raw capacity
run with required onboarding metrics; when an AI/media metric, invocation key,
or forbidden provider URL is present in that run; or when
`paid_per_request_ai_media` is missing or non-zero.

## Surfaces checked

The checker scanned committed product manifests and lockfiles
(`backend/Cargo.toml`, `backend/crates/*/Cargo.toml`,
`backend/dependency-probes/Cargo.toml`, `backend/Cargo.lock`,
`web/package.json`, `web/package-lock.json`), deploy configuration
(`deploy/compose.yaml`, `deploy/compose.recovery.yaml`, `deploy/Containerfile`,
`deploy/otel/otel-collector.yaml`, `deploy/scripts/run-k6.sh`,
`deploy/k6/onboarding_capacity.js`, `deploy/k6/wait_and_run.sh`), application
source (`web/src/**` and `backend/crates/*/src/**`), the T317 raw k6 summary,
and the versioned cost worksheet.

A nested lockfile entry for `@firebase/ai` is allowed only as a transitive
install of the Firebase umbrella package. Direct `@firebase/ai` product
dependencies remain forbidden. Firebase Auth configuration is not treated as
AI/media provider configuration.

## Capacity-run metric names

The T317 raw summary contained these metric names and no AI/media metric or
recorded invocation among them:

`checks`, `data_received`, `data_sent`, `http_req_blocked`,
`http_req_connecting`, `http_req_duration`,
`http_req_duration{expected_response:true}`, `http_req_failed`,
`http_req_receiving`, `http_req_sending`, `http_req_tls_handshaking`,
`http_req_waiting`, `http_reqs`, `iteration_duration`, `iterations`,
`onboarding_interactive`, `onboarding_save`, `onboarding_sessions`.

## Paid per-request AI/media (worksheet record)

| Field | Value |
| --- | --- |
| `paid_per_request_ai_media.operations_per_month` | 0 |
| `paid_per_request_ai_media.usd_per_month` | USD 0.00 |
| `paid_per_request_ai_media.attribution` | `not_applicable` |

## Scope notes

FR-COST-001 forbids AI generation, image generation, TTS, speech recognition,
pronunciation assessment, and any paid per-request AI or media operation in
this slice. This report records that absence for the T317 capacity run and the
committed product/cost surfaces. It does not certify SC-007 latency or the
CL-002 USD 100/month envelope.

Bearer tokens, service-account material, database credentials, and identity
subjects are not present in this report.
