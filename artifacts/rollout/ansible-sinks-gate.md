# Production TLS proxy and telemetry sink acceptance gate

**Feature**: `001-language-profile-onboarding`
**Task**: T327
**Date**: 2026-10-06
**Status**: **`pending` — production Ansible inventory not approved — gate `closed`**

This file records the Phase 26 rollout-gate **acceptance evaluation** for the production
TLS reverse-proxy product and production telemetry sink products against retention,
alerts, redaction, and the USD 100/month cost ceiling (research.md §14, ADR-0006).

It is a gate record, not a proxy implementation, not a sink-product selection, not a
production inventory, and not an open production rollout approval.

T246 documented reverse-proxy request/connection bounds without implementing a proxy or
choosing a product. T272 implemented application JSON stdout logs and OTLP traces/metrics
to a local collector. T324 archived autonomous acceptance evidence and left production
telemetry retention/alert wiring **not** approved. T327 does **not** add nginx, Caddy,
HAProxy, TLS material, production collector exporters, or playbooks under this
application repository.

Existing `deploy/ansible/` content belongs to the separate agent-orchestration
Temporal/mTLS stack and is **not** the language-profile-onboarding ingress proxy or
telemetry sink (T246).

## Gate status

| Field | Value |
|-------|--------|
| Handoff / gate-record status | `pending` |
| Production TLS proxy / telemetry-sink gate | **`closed`** |
| Production Ansible inventory | **not approved** |
| Chosen TLS proxy product | **unselected** (not accepted) |
| Chosen log / trace store products | **unselected** (not accepted) |
| Application log/trace interfaces | **stdout JSON + OTLP** (T272; remain the only approved application transports) |
| Local Compose collector sink | debug exporter only (`deploy/otel/otel-collector.yaml`); **not** production |
| Allowed close-as-passed condition | External Ansible, owned outside this repository, names the proxy and sink products, applies T246 one-trusted-hop and request/connection bounds, and proves 60-day log / 14-day trace retention, approved alerts, redaction, restore behavior, and the total USD 100/month ceiling |

Status remains `pending` and this production gate remains `closed` until that close
condition is met. This record itself is not a pass.

```json
{
  "schema_version": "ansible-sinks-gate/1",
  "task": "T327",
  "handoff_status": "pending",
  "production_gate": "closed",
  "production_inventory_approved": false,
  "tls_proxy_product": "unselected",
  "telemetry_sink_products": "unselected",
  "one_trusted_hop_contract": "required_not_applied_to_a_chosen_product",
  "application_log_transport": "stdout_json",
  "application_trace_metric_transport": "otlp_http_protobuf",
  "local_collector_exporter": "debug",
  "log_retention_days_required": 60,
  "trace_retention_days_required": 14,
  "tls_proxy_acceptance": "not_accepted",
  "retention_acceptance": "not_accepted",
  "alerts_acceptance": "not_accepted",
  "redaction_acceptance": "not_accepted",
  "restore_acceptance": "not_accepted",
  "cost_ceiling_usd_per_month": 100,
  "cost_envelope_usd_per_month": 54.0,
  "telemetry_sinks_line_usd_per_month": 15.0,
  "cost_sku_acceptance": "not_accepted",
  "orchestration_ansible_is_not_this_ingress": true,
  "acceptance_record_ref": "artifacts/acceptance/record.md",
  "proxy_bounds_ref": "deploy/PROXY_BOUNDS.md",
  "telemetry_ref": "backend/crates/api_runtime/src/observability/telemetry.rs",
  "local_collector_ref": "deploy/otel/otel-collector.yaml",
  "cost_worksheet_ref": "deploy/cost/feature-cost-inputs.yaml",
  "cost_report_ref": "artifacts/capacity/cost-report.md",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3"
}
```

## Research §14 / ADR-0006 exit criterion

Research.md §14 closes this item **before** the external Ansible production inventory is
approved:

1. The chosen proxy **MUST** preserve the one-trusted-hop source contract (T246 / ADR-0004).
2. Log stores **MUST** expire application logs after **60 days**.
3. Trace stores **MUST** expire traces after **14 days**.
4. Sinks **MUST** enforce the approved alerts, redaction, and restore behavior.
5. VPS + backup + DNS/TLS + telemetry sinks **MUST** remain at or below **USD 100/month**
   near 1,000 users (CL-002 / FR-COST-002).
6. Application interfaces **MUST** stay structured JSON on stdout and OTLP to the local
   collector (ADR-0006). Changing the monitoring sink is an Ansible collector-config change
   only; it MUST NOT require a vendor SDK in the application.

No production inventory in this repository names a proxy SKU or a log/trace store SKU.
Therefore none of items 1–5 can be accepted for production. Item 6 is the in-repo
application boundary already implemented by T272 and is **not** a substitute for sink
acceptance.

## Acceptance against retention, alerts, redaction, and cost ceiling

Each row is the T327 evaluation. In-repo application or worksheet evidence is **not**
production-product acceptance.

| Axis | Required | In-repo evidence (not a production pass) | Production product evidence | Verdict |
|------|----------|------------------------------------------|-----------------------------|---------|
| TLS proxy product | Chosen terminator MUST preserve the T246 one-trusted-hop `Forwarded` contract and request/connection/timeout bounds (research.md §14, ADR-0004, ADR-0006). | Bounds are documented in `deploy/PROXY_BOUNDS.md`. No nginx, Caddy, HAProxy, or other terminator is implemented here. `deploy/ansible/` is the agent-orchestration Temporal/mTLS stack, not this ingress. | No approved production TLS proxy product or inventory integers | **`not_accepted`** |
| Retention | Logs **60 days**, traces **14 days** (CL-001, ADR-0006). Ansible renders one central lifecycle into application, database-retention, backup, and **monitoring** settings. | Application defaults `LEWO_RETENTION_LOG_DAYS=60` and `LEWO_RETENTION_TRACE_DAYS=14` (`backend/crates/api_runtime/src/config/settings.rs`). Local collector has **no** retention pipeline (`deploy/otel/otel-collector.yaml` debug exporter). Database 90-day analytics / 365-day audit cleanup is not this sink gate. | No approved log or trace store; no production retention TTL evidence | **`not_accepted`** |
| Alerts | Every identity-mapping conflict alerts immediately. Monitoring alerts on **5 consecutive** synchronization failures **or** **>5%** fallback/errors across **at least 20 attempts in 24 hours** (FR-OBS-004, CL-002, ADR-0006). Restart-rate monitoring of the application unit remains an Ansible requirement (ADR-0004 / T246). | Application emits bounded signals and mapping-conflict alerts (T273 / T086). Fault-injection hooks exist (`fault_injection_`). Those suites are not production pager/sink wiring. | No chosen sink, alert rule, or notification destination | **`not_accepted`** |
| Redaction | Logs, traces, metrics, and error bodies MUST exclude bearer tokens, raw external subjects, trust material, selected language values, and raw network addresses (FR-SEC-005, ADR-0006). User/subject/event/operation/session/assignment/trace IDs MUST NOT be metric labels (FR-OBS-003). | Application JSON/OTLP pipeline and label-prohibition tests are the application boundary. Local debug exporter does not prove a production store will refuse or redact prohibited fields. | No production store redaction policy or evidence | **`not_accepted`** |
| Restore | Log/trace store restore behavior MUST be recorded for the chosen monitoring destination (research.md §14). | PostgreSQL backup/restore evidence in `artifacts/recovery/` is application-database recovery only. | No production sink restore procedure, drill, or destination | **`not_accepted`** |
| Cost ceiling | Public rollout **≤ USD 100/month** at ~1,000 first-year users (FR-COST-002, CL-002). Chosen sink MUST fit the `telemetry_sinks` line **and** the total ceiling. | Worksheet `deploy/cost/feature-cost-inputs.yaml`: approved total **USD 54.00**, `telemetry_sinks` **USD 15.00**, ceiling **USD 100.00**. T318 / T324 recorded validator PASS. Product SKUs remain unselected. | No production sink invoice, SKU, or measured egress against the line | **`not_accepted`** (envelope only) |

T324 combined capacity verdict remains PASS for the **projected** envelope. That worksheet
is explicitly **not** production sink-product selection. A later SKU that exceeds
USD 15.00/month for sinks is still acceptable only if the **approved total** stays at or
below USD 100.00; a SKU that pushes the total over the ceiling **MUST** keep this gate
closed.

## One-trusted-hop proxy contract (required of any later-chosen product)

T246 (`deploy/PROXY_BOUNDS.md`) is the bound Ansible configuration requirement. T327 does
not replace it. Any later-chosen TLS terminator MUST:

1. Be the only public listener; terminate TLS; forward to the private application port.
2. Strip inbound client `Forwarded` and `X-Forwarded-For`.
3. Write **exactly one** RFC 7239 `Forwarded` header with a single `for=` client IP.
4. Present a socket peer that Ansible also places in `LEWO_TRUSTED_PROXY_PEER`.
5. Enforce the 64 KiB ingress body ceiling and finite header/connection/timeout bounds in
   T246, large enough for 25 concurrent onboarding sessions and well below the 10,000
   pre-auth scope ceiling.
6. Keep PostgreSQL and collector ports private.

Exact `maxconn`, accept-rate, idle timeout, and upstream-timeout integers remain inventory
settings for the **chosen** product. They are **not** invented here. They MUST be recorded
when a later authorized operator actually accepts a product.

Product choice (nginx vs Caddy vs another TLS terminator) remains **unselected**.

## Application interfaces that MUST stay unchanged

| Interface | Bound implementation | Production implication |
|-----------|----------------------|------------------------|
| Authoritative application logs | Structured JSON on stdout (`backend/crates/api_runtime/src/observability/telemetry.rs`) | Ansible may ship stdout to a log store; it MUST NOT require an OpenTelemetry log signal or a vendor logging SDK in the application |
| Traces and bounded-cardinality metrics | OTLP HTTP/protobuf to the local collector (`LEWO_OTEL_OTLP_ENDPOINT`, default `http://127.0.0.1:4318`) | Production destination is the Ansible-configured collector exporter; sink replacement MUST NOT change this application boundary |
| Export failure | Non-blocking; never fails a product request (ADR-0006) | Sink outage is an operations incident, not an application 5xx |
| Local substitute | `deploy/otel/otel-collector.yaml` debug exporter | **Forbidden** as production monitoring evidence |

## Bound prior evidence

| Binding | Path / identity |
|---------|-----------------|
| T246 proxy bounds (product unselected) | `deploy/PROXY_BOUNDS.md` |
| T272 JSON/OTLP pipeline | `backend/crates/api_runtime/src/observability/telemetry.rs` |
| T286 local collector (debug exporter) | `deploy/otel/otel-collector.yaml` |
| T294 / T318 cost envelope | `deploy/cost/feature-cost-inputs.yaml`; `artifacts/capacity/cost-report.md` (USD 54.00 / USD 100.00; `telemetry_sinks` USD 15.00) |
| T324 acceptance record | `artifacts/acceptance/record.md` (production telemetry retention/alert wiring **not** approved there) |
| Research §14 exit criterion | `specs/001-language-profile-onboarding/research.md` |
| ADR-0006 observability and Ansible boundary | `specs/001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md` |
| T297 RC image digest | `artifacts/security/image-digest.txt` (`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`) |

T325 independently keeps production guided onboarding blocked. Closing or leaving this
Ansible-sinks gate pending does **not** enable public onboarding.

## Close conditions (external; not claimed by T327)

This gate MAY move from `closed` to closed-as-passed only when **all** of the following
are true, recorded by the owning external Ansible inventory or a later authorized rollout
operator — not by this task:

1. A TLS proxy product is named and configured to preserve the T246 one-trusted-hop
   contract and request/connection/timeout bounds, with the finite inventory integers
   written down.
2. Production log storage enforces **60-day** expiration for application logs.
3. Production trace storage enforces **14-day** expiration.
4. Approved alerts are wired on the chosen sink: every mapping conflict; five consecutive
   synchronization failures; fallback/error rate above 5% across at least 20 attempts in
   24 hours; plus application restart-rate monitoring from ADR-0004.
5. The chosen stores enforce FR-SEC-005 / ADR-0006 redaction (no tokens, raw subjects,
   trust material, selected language values, or raw network addresses in retained
   telemetry).
6. Restore behavior for the monitoring destination is recorded (research.md §14); PostgreSQL
   backup/restore evidence in `artifacts/recovery/` is **not** a substitute for sink restore.
7. Measured or contracted VPS + backup + DNS/TLS + telemetry-sink cost stays at or below
   USD 100/month at the approved scale, with the sink inside the worksheet envelope.
8. The application still emits only stdout JSON and OTLP; no vendor SDK is introduced.

Do not invent proxy hostnames, sink URLs, credentials, API keys, or inventory paths here.

## Non-claims

- T327 did **not** implement a TLS reverse proxy or select nginx, Caddy, HAProxy, or any
  other terminator.
- T327 did **not** select a production log or trace store, configure collector exporters
  beyond the local debug sink, or approve a production Ansible inventory.
- This file is **not** passing acceptance evidence that production telemetry
  retention/alert wiring is operational.
- `deploy/ansible/` (agent-orchestration Temporal/mTLS) is **not** this feature's ingress
  or sink.
- Neighboring T325 policy-principal, T326 catalogue, T328 browser matrix, T329 Firebase
  privacy, T330 experiment activation, T331 early-dependency index, and T332 RC summary
  are out of scope.
- Secrets, tokens, credentials, issuer/subject values, and environment dumps are not
  recorded here.
