# Capacity cost evidence

- Task: T318
- Feature: `001-language-profile-onboarding`
- Refs: FR-COST-001, FR-COST-002, CL-002, RISK-014
- Recorded at: 2026-10-06T13:08:41Z
- Scale: approximately 1,000 first-year users, 25 concurrent onboarding sessions
- Cost inputs: `deploy/cost/feature-cost-inputs.yaml`
- Cost inputs SHA-256:
  `a032eddee34c3d669549e2ac942a637ff5b9e68f6bd640e5fe569caa25f7deb7`
- Validator: `deploy/scripts/validate-feature-cost.py`
- Python: 3.14.7

This report is the projected monthly infrastructure envelope at the approved
scale. It does not measure k6 latency (T317 / `artifacts/capacity/latency-report.md`)
and does not verify product-manifest or capacity-run AI/media absence (T319).

## Result

| Gate | Required | Measured | Verdict |
| --- | --- | --- | --- |
| Approved monthly total | <= USD 100.00 | USD 54.00 | pass |
| Worksheet ceiling | USD 100.00 | USD 100.00 | pass |
| Currency | USD | USD | pass |
| Schema | `feature-cost-inputs/1` | `feature-cost-inputs/1` | pass |
| Line-item sum matches approved total | USD 54.00 | USD 54.00 | pass |
| Paid per-request AI/media operations | 0 | 0 | recorded on worksheet |
| Paid per-request AI/media cost | USD 0.00 | USD 0.00 | recorded on worksheet |

**Overall: PASS.** The exact validator output was:

```text
validate-feature-cost OK: approved_total_usd_per_month=USD 54.00 at ~1000 first-year users (gate: approved total <= USD 100.00/month)
```

## Command

```bash
python3 deploy/scripts/validate-feature-cost.py
```

The same result was obtained with an explicit worksheet path:

```bash
python3 deploy/scripts/validate-feature-cost.py deploy/cost/feature-cost-inputs.yaml
```

Both invocations exited 0. The validator fails closed when the worksheet is
unreadable, internally inconsistent, or when `approved_total_usd_per_month`
exceeds USD 100/month.

## Line items at projected scale

Amounts are USD per calendar month. Only `applicable: true` items contribute to
the approved total. Attribution for every infrastructure line is `system`.

| Line | Applicable | USD / month | Notes |
| --- | --- | --- | --- |
| `vps` | yes | 24.00 | Single self-managed VPS (ADR-0006) sized for one application replica, PostgreSQL 18.4, and the OpenTelemetry Collector at the approved 25-session workload. Envelope covers a common 4 vCPU / 8 GiB class. |
| `postgresql_storage` | yes | 5.00 | Durable PostgreSQL volume incremental to the VPS root disk for identity, language-profile, onboarding, and retention data at ~1,000 users. |
| `off_host_backups` | yes | 8.00 | Daily encrypted logical pg_dump to off-host object storage, 90-day retention, checksum verification, and quarterly isolated restore (RPO <=24h, RTO <=4h). |
| `dns_tls` | yes | 2.00 | DNS for the production hostname plus TLS termination at the Ansible-managed reverse proxy. Let's Encrypt (or equivalent ACME) assumed at USD 0; this line is the domain/DNS envelope. |
| `telemetry_sinks` | yes | 15.00 | Production log/trace store and egress for 60-day logs and 14-day traces, bounded-cardinality metrics, and the approved alerts. Local Compose uses the collector debug exporter at USD 0. |
| `browser_provider` | yes | 0.00 | Default Safari latest-two-major evidence path is owned real macOS devices (incremental provider subscription USD 0). |

**Applicable line-item sum: USD 54.00.** Headroom to the CL-002 / FR-COST-002
ceiling: USD 46.00/month.

## Paid per-request AI/media (worksheet record)

The versioned worksheet records an explicit zero-cost, zero-operation block for
FR-COST-001. This is cost-envelope evidence only; T319 remains the authority
for verifying that no AI/media dependency, provider configuration, capacity-run
metric, or recorded invocation exists.

| Field | Value |
| --- | --- |
| `paid_per_request_ai_media.operations_per_month` | 0 |
| `paid_per_request_ai_media.usd_per_month` | USD 0.00 |
| `paid_per_request_ai_media.attribution` | `not_applicable` |

## Scope notes

Production VPS, TLS-proxy, object-storage, and telemetry-sink product SKUs are
not selected in this repository (research.md §14 remains a rollout gate). Chosen
products MUST remain inside the corresponding line items and the USD 100/month
ceiling. Secrets, tokens, credentials, and identity subjects are not present in
this report or the committed cost worksheet.
