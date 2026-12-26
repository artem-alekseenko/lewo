# Reverse-proxy request and connection bounds

**Feature**: `001-language-profile-onboarding`
**Task**: T246
**Date**: 2026-09-10
**Status**: **External Ansible configuration requirements — proxy not implemented here**

This document records the reverse-proxy **request and connection bounds** that production
Ansible MUST apply. It does not implement a TLS reverse proxy, select a proxy product, or
approve a production inventory. Those remain outside this application repository
([ADR-0006](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md),
[research.md §14](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/research.md#14-explicitly-bounded-follow-up-research-and-rollout-gates)).

## Ownership

| Concern | Owner | This repository |
|---------|-------|-----------------|
| TLS reverse proxy, public listener, OS firewall, secrets, production inventory | External Ansible (outside this repository) | Requirements only (this file) |
| Application image, local Compose, runtime settings schema (`LEWO_TRUSTED_PROXY_PEER`), health/migration | This application repository | Yes |
| Proxy product selection, sink retention/alert/cost acceptance | Rollout gate T327 (`artifacts/rollout/ansible-sinks-gate.md`) | Not this task |

Ansible outside this repository owns OS hardening, firewall rules, the TLS reverse proxy,
container runtime, immutable image-digest promotion, secrets, and monitoring sinks
(ADR-0006). The application repository owns the `Containerfile`, Compose topology used for
development/integration, runtime configuration schema, and health/migration behavior —
not production host credentials or playbooks.

Do **not** add nginx/Caddy/HAProxy templates, TLS material, or production proxy playbooks
under this tree. The proxy is configured in `config-cherryserver`; `deploy/ansible/`
holds only the runbooks.

## Topology the bounds assume

Production has one application replica on one VPS (ADR-0006):

1. Only the Ansible-managed host reverse proxy is public.
2. The proxy terminates TLS, applies the request and connection bounds in this file, and
   forwards to the **private** application listener.
3. PostgreSQL and OpenTelemetry Collector ports are never public.
4. Direct public access to the application port is blocked (ADR-0004).

The Axum process accepts traffic only from **one** Ansible-managed trusted reverse proxy
and configures that exact peer via `LEWO_TRUSTED_PROXY_PEER`. A second application replica
would multiply in-memory GCRA quotas and is not approved without a new ADR
(ADR-0004, research §11).

## One-trusted-hop source contract

Research §14 requires that any later-chosen proxy product preserve this contract. Ansible
MUST configure the proxy so that:

1. Inbound client `Forwarded` and `X-Forwarded-For` headers are **stripped**.
2. The proxy writes **exactly one** RFC 7239 `Forwarded` header with a single `for=`
   client IP (no obfuscated, unknown, or chained hops).
3. The proxy does not append additional forwarding hops and does not forward
   `X-Forwarded-For` as authority.
4. The socket peer that the application observes is the configured proxy address that
   Ansible also places in `LEWO_TRUSTED_PROXY_PEER`.

The application trusts `Forwarded` only from that exact peer, rejects multiple, obfuscated,
or malformed values, and **ignores** `X-Forwarded-For` (ADR-0004). Proxy misconfiguration
that presents more than one hop, or a peer other than the configured allowlist, is a
security defect, not an application workaround.

Product choice (nginx vs Caddy vs another TLS terminator) is **not** selected here. T327
records the chosen product against this contract.

## Request bounds

These ceilings come from FR-SEC-002 / CL-002 and the application HTTP boundary
(ADR-0004). The proxy MUST enforce them at ingress so oversized or unbounded requests never
reach the private listener as an unbounded body or header stream. The application still
enforces the same ceilings on its routes; proxy bounds are the outer fail-closed layer.

| Surface | Bound | Proxy requirement |
|---------|-------|-------------------|
| Bearer / JWT credential | **16 KiB** | Request-header buffers MUST accept one `Authorization` field whose bearer value is 16 KiB plus the `Bearer ` prefix and ordinary hop headers. A default 8 KiB header buffer is insufficient. |
| Event envelope body | **16 KiB** | Application-enforced on the event route. Ingress MAY share the mutation body ceiling below. |
| Profile mutation body | **64 KiB** | Largest approved request body. The proxy **MUST** reject request bodies larger than **64 KiB**. |
| `ScreenDocument` response | **256 KiB** | Response buffering MUST NOT truncate a valid document at or under 256 KiB. |
| JSON decode body (fail-closed) | **64 KiB** | Matches the largest approved request body; not a second, looser ingress ceiling. |

**Ingress body ceiling (required):** `client_max_body_size` or the equivalent MUST be
**64 KiB** (65536 bytes) and MUST NOT be larger. Route-specific 16 KiB event and JWT
limits remain application-enforced and MUST NOT be relaxed at the proxy.

**Header ceiling (required):** the proxy MUST accept the 16 KiB JWT bearer. It MUST still
reject unbounded header blocks (finite header-buffer count and size). Do not raise header
limits to megabytes to “make JWT work.”

Oversized bodies at ingress SHOULD be rejected before proxy buffering copies them onto the
application connection. The typed application result `input_limit_exceeded` (FM-SEC-001)
remains the product error for requests that pass ingress and fail application limits.

## Connection bounds

ADR-0004 accepts that a process restart clears in-memory GCRA buckets and can grant one
fresh burst (120 pre-auth requests per scope per minute; 60 reads / 10 mutations /
60 events per authenticated user per minute). That extra burst is covered by
**reverse-proxy connection and body limits** plus **restart-rate monitoring**, not by
introducing Redis.

Ansible MUST configure **finite** connection bounds on the public TLS listener:

| Bound | Requirement | Why |
|-------|-------------|-----|
| Concurrent connections | Finite, documented cap on accepted client connections to the public proxy | Bounds how many simultaneous clients can obtain a fresh limiter burst after an application restart. Unbounded `maxconn` is not an approved configuration. |
| New-connection rate | Finite accept / connection-rate limit at the proxy or host firewall in front of it | Same restart-burst risk; a restart storm must not convert into unbounded accepted sockets. |
| Idle / keepalive timeout | Finite; connections MUST NOT be held open indefinitely | Prevents pinning the single replica behind idle sockets. |
| Upstream connections to the app | Finite pool or concurrent-upstream cap sized for **one** replica | The application is a single replica; the proxy MUST NOT open an unbounded fan-out to it. |

The approved interactive workload is **25 concurrent onboarding sessions** (CL-002). The
connection cap MUST be large enough for that workload and MUST remain a documented finite
value. This file does **not** invent a new numeric `maxconn` that the ADRs did not set.
The exact integer is an Ansible inventory setting for the chosen proxy product and MUST be
recorded when T327 accepts that product. It MUST stay well below the application’s
pre-auth map ceiling of **10,000** scopes (ADR-0004) so ingress cannot create an
unbounded set of abuse-scope keys by opening unlimited sockets.

Restart-rate monitoring of the application unit remains an Ansible/operations requirement
from ADR-0004; it is not implemented in this repository as part of T246.

## Timeouts (finite, workload-compatible)

CL-002 requires p95 screen interactivity and p99 save terminal time within **two seconds**
at the approved 25-session workload. Proxy request and upstream timeouts MUST be **finite**
and MUST NOT be shorter than those two-second product targets. They MUST NOT be left
unbounded. Exact timeout seconds are inventory settings for the chosen product (T327),
not a new application constant.

## What this file does not do

- Does not implement or vendor a reverse proxy in this repository.
- Does not choose nginx, Caddy, HAProxy, or any other TLS terminator (research §14 / T327).
- Does not approve telemetry sinks, retention, alerts, redaction, or the USD 100/month
  ceiling (those are T327 together with the chosen proxy product).
- Does not change `LEWO_TRUSTED_PROXY_PEER` parsing, `Forwarded` parsing, or application
  rate limiters.
- Does not authorize a second application replica or a shared/Redis limiter.

## Normative references

- [ADR-0004](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md) — trusted reverse proxy, one-hop `Forwarded`, in-memory limiter, restart-burst coverage by proxy connection/body limits.
- [ADR-0006](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md) — Ansible-managed public TLS proxy applies request body and connection bounds; proxy not an application deployable.
- [research.md §11](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/research.md#11-rate-limiting-and-trusted-proxy-boundary) — trusted-proxy topology and restart/connection-limit pairing.
- [research.md §14](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/001-language-profile-onboarding/research.md#14-explicitly-bounded-follow-up-research-and-rollout-gates) — TLS proxy product remains a rollout gate; chosen proxy MUST preserve the one-trusted-hop source contract.
- FR-SEC-002, FR-SEC-003, CL-002 — request-size and rate-limit numbers the proxy bounds wrap.
