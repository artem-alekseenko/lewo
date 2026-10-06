# Safari latest-two-major evidence procedure

**Feature**: `001-language-profile-onboarding`
**Task**: T244
**Date**: 2026-09-10
**Status**: **Procedure and result schema only — not execution evidence**

This document prepares the real Apple Safari evidence procedure and the result schema
required by FR-A11Y-011, CL-002, and research.md §14 (Latest-two Safari evidence
environment). Execution records are produced only after the release-candidate (RC) image
exists (T297) and MUST be written to `artifacts/browser/safari-execution.md` by an
external release operator on **real macOS** or an **approved browser provider** after
T322 records the manual-gate handoff. This file MUST NOT be treated as a
pass, a browser-matrix gate, or a substitute for those execution records (T328 MUST NOT
accept procedure templates alone).

Playwright WebKit (`web/playwright.config.ts` project `webkit`, including
`devices["Desktop Safari"]`) is **supporting automation only** (T241). It is not Safari
and MUST NOT be recorded as Safari latest-two-major evidence. Playwright has no Safari
browser type, no Safari `use.channel`, and cannot launch or attach Safari.app. The external Safari release operator MUST
NOT use Playwright as a Safari execution route.

## Evidence role

| Surface | Evidence role |
|---------|----------------|
| Real Apple Safari, latest two **stable** majors, on real macOS or an approved provider that exposes Safari.app | Required external release evidence (T322 records the handoff; an external operator executes this procedure in Safari.app) |
| Playwright bundled WebKit (`web/playwright.config.ts` project `webkit`) | Supporting automation only (T241). Not Safari. |
| Playwright `devices["Desktop Safari"]` user agent / `--browser webkit` / `connectOptions` / omitted browser type | Supporting automation only, or Chromium-by-default. MUST NOT be recorded as Safari latest-two-major evidence. |
| Real Google Chrome / Microsoft Edge / Mozilla Firefox | Out of scope here (T242 / T243 / T320 / T321). |
| Assistive-technology matrix | Out of scope here (T245 / T323) |

T241 registers Chromium, Firefox, and WebKit as `supporting-automation-only` and MUST NOT
gain named `safari-current-stable` / `safari-previous-stable` release-evidence projects.
The external Safari release operator MUST complete the keyboard flows below in **Safari.app** on real macOS or on an
approved provider session that exposes Safari.app. Playwright MUST NOT be the driver:
it cannot launch Safari.app via `executablePath`, has no branded Safari `use.channel`,
and a Playwright `connectOptions.wsEndpoint` without a Safari browser type is consumed
by Playwright’s default Chromium engine. Omitting `connectOptions` launches bundled
WebKit. `--browser webkit` selects bundled WebKit. None of those are CL-002 stable
Safari majors.

## Scope

Cover **two** cells. Safari majors are recorded independently of Chrome, Edge, or Firefox.

| Product | Slot | Meaning |
|---------|------|---------|
| Apple Safari | `current-stable` | Highest shipping **stable** Safari major at execution date, running on macOS |
| Apple Safari | `previous-stable` | Immediately prior **stable** Safari major, running on macOS |

Safari Technology Preview, beta, iOS/iPadOS Safari, and Playwright-packaged WebKit are
not slots. Two majors MAY require two macOS versions or two approved-provider sessions;
do not reuse a single Safari.app binary for both slots. A cell is incomplete until every
required result-schema field below is filled with values observed at execution time.

Chrome, Edge, Firefox, and AT procedures are neighboring tasks and are not authored here.

## Preconditions (external execution after the T322 handoff)

Do **not** execute this procedure until all of the following exist:

1. Immutable RC image digest recorded at `artifacts/security/image-digest.txt` (T297).
2. Same-origin RC stack serving the production Vue build and `api_runtime` from that
   digest. This is the only HTTP origin under test.
3. Bounded synthetic identity fixtures loaded **into that RC stack** (non-production
   `identity_access` principals). Never use production Firebase credentials, signing keys,
   identity data, or backups (`quickstart.md` Prerequisites).
4. Exact Apple Safari environments for the two cells above on **real macOS** or an
   **approved browser provider** that exposes Safari.app (not WebKit-in-Playwright).
   Default Playwright WebKit is not a valid browser.

Until those exist, leave execution fields unfilled. Unfilled fields are not a pass.

Host-local `cargo run -p api_runtime --bin guided_server` (T222/T240) is **not** the RC
stack. The external Safari release operator MUST NOT start it, MUST NOT bind a disposable backend to `127.0.0.1:8080`
for this evidence, and MUST NOT assert persisted state from that helper. Playwright
MUST NOT `route.fulfill` ScreenDocument or mutation responses; the RC `api_runtime`
issues them. Playwright MUST NOT be used to drive these Safari cells.

## Identify latest two stable majors

Record the identification date (`executed_on`) before selecting environments. Majors are
those current **on that date**, not the date this procedure was authored.

1. **Safari current-stable**: read the current Safari Stable major from Apple’s Safari
   release notes / macOS software updates, then confirm on the session via
   Safari → About Safari (or the approved-provider session capability that names
   **Safari**, not WebKit).
2. **Safari previous-stable**: the Safari Stable major immediately below current-stable.
   Obtain a matching **Safari.app** environment for that major (often a prior macOS
   version or a second approved-provider session). Do not substitute Playwright WebKit,
   Safari Technology Preview, or iOS Safari.

Reject a cell when:

- the product name is Playwright, WebKit, Chromium, Chrome, Edge, Firefox, or Safari
  Technology Preview;
- `browser_name` is not real Apple Safari (`Safari` or `Apple Safari`);
- the user agent equals Playwright `devices["Desktop Safari"]` or contains `Playwright`;
- the recorded major is not one of the two Safari Stable majors identified that day;
- the host OS is not macOS (iOS/iPadOS Safari is not a slot);
- only one major is present;
- Playwright is used as the driver (bundled WebKit, Chromium default, or a websocket
  attach that is not Safari.app).

## Execute in Safari.app (keyboard)

The only executable route is **Safari.app** on real macOS or an approved provider that
exposes Safari.app. There is no Playwright Path A for this evidence.

On the identified Safari.app major, load the RC origin and complete the guided, compact,
and safe-fallback keyboard flows and pass conditions below. Record the Safari and macOS
versions from Safari → About Safari and About This Mac (or the approved-provider
capability that reports the same Safari.app product, not WebKit).

Do not add release-evidence projects to `playwright.config.ts`. Do not run
`npx playwright test` against these cells. Do not pass `--browser webkit`. Playwright
WebKit remains supporting only (T241). An approved provider MAY host the same Safari.app
keyboard sequence; it MUST still expose Safari.app and MUST NOT substitute a WebKit or
Playwright product.

`LEWO_SAFARI_HOST_KIND` MUST be `macos` or `approved-provider`. When `macos`,
`LEWO_SAFARI_PROVIDER_NAME` MUST be `local-macos`. When `approved-provider`,
`LEWO_SAFARI_PROVIDER_NAME` MUST be the approved provider's product name and MUST NOT
name WebKit or Playwright as the browser.

### RC fixture and auth setup

The external Safari release operator MUST load four bounded synthetic bearers into the **running RC stack** so one
Safari.app window sequence can complete all required journeys without resetting the RC
process between tests. The production Vue build receives each bearer only through the
test-only composition hook `__LEWO_EXPLICIT_AUTH_COMPOSITION__` (`kind: "test"`) in that
Safari.app session. Do not pass tokens via Vite mode, public env, query parameters, or
storage. Do not use production Firebase. Do not reuse `LEWO_GUIDED_TEST_BEARER` from
host-local `guided_server` unless that exact bearer is one of the RC stack's synthetic
principals **and** the other three RC identities still exist in the same stack
(`guided_server`'s single-bearer verifier cannot cover compact and safe-fallback).

| Journey | Env | RC stack MUST do for that principal |
|---------|-----|--------------------------------------|
| Guided | `LEWO_RC_SYNTHETIC_TOKEN_GUIDED` | `POST /api/v1/onboarding/screen-documents:resolve` returns HTTP 200 whose required component is guided (`role_explanation` then `language_role_selector`). Presentation locale `ar`. |
| Compact | `LEWO_RC_SYNTHETIC_TOKEN_COMPACT` | Same resolve path returns HTTP 200 whose required component is `compact_language_profile_selector`. Presentation locale `he`. Provision via sticky compact assignment (or equivalent RC fixture), not by fulfilling the document in the browser. |
| Safe fallback | `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | Same resolve path returns HTTP 406 `screen_compatibility_unavailable` so the client enters `compatibility_fallback`. |
| Script/region | `LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION` | Separate unused guided principal so script/region save cannot collide with the Arabic guided completion. Locale `en`. |

Tokens MUST NOT appear in logs, reports, or committed files. Persistence checks use
same-origin `GET /api/v1/language-profile` with the same bearer.

Shared RC environment (export once per host session):

```bash
cd web
export LEWO_RC_ORIGIN='<rc-same-origin-url>'
export LEWO_RC_WEBSERVER_COMMAND='<rc-stack-start-or-true-if-already-listening>'
export LEWO_SAFARI_HOST_KIND='macos-or-approved-provider'
export LEWO_SAFARI_PROVIDER_NAME='local-macos-or-approved-provider-product'
export LEWO_RC_SYNTHETIC_TOKEN_GUIDED='<bounded-synthetic-guided-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_COMPACT='<bounded-synthetic-compact-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK='<bounded-synthetic-safe-fallback-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION='<bounded-synthetic-localization-bearer>'
```

`LEWO_RC_ORIGIN` MUST be the RC image same-origin URL, not Vite `npm run dev` and not
the T194 loopback origin `http://127.0.0.1:5173`. `LEWO_RC_WEBSERVER_COMMAND` MUST start
or reuse the production Vue build plus `api_runtime` from the T297 digest, never Vite.
If the origin is already up, the external Safari release operator MAY set `LEWO_RC_WEBSERVER_COMMAND=true` (POSIX).

The external Safari release operator fills the RC origin, webServer command, host kind, provider name, and synthetic
fixture tokens after the RC image exists. Placeholders below are not a pass. Do not
commit provider credentials or tokens.

Two cells (exact external Safari.app sequence). Repeat the sequence on each identified
Safari.app major. Do not run Playwright.

Cell `safari` × `current-stable`:

1. On the current-stable macOS or approved-provider session, open **Safari.app** (not
   Technology Preview, not a WebKit shell).
2. Confirm Safari → About Safari reports the current-stable major identified that day.
3. Confirm About This Mac (or the provider OS capability) reports **macOS**.
4. Start or reuse the RC stack (`LEWO_RC_WEBSERVER_COMMAND` against `LEWO_RC_ORIGIN`).
5. Load `LEWO_RC_ORIGIN` in that Safari.app window and complete the guided, compact,
   and safe-fallback keyboard flows below with the matching synthetic tokens.

Cell `safari` × `previous-stable`:

1. On the previous-stable macOS or approved-provider session, open **Safari.app** for
   that major (a second macOS version or provider session; do not reuse the
   current-stable Safari.app binary).
2. Confirm Safari → About Safari reports the previous-stable major identified that day.
3. Confirm the host OS is **macOS**.
4. Load the same RC origin and complete the same three keyboard flows.

`npm run test:e2e:browser-matrix --prefix web` is the quickstart §9 script name; the
handoff task does not create that script. If that script exists at external execution
time, it MUST NOT bind
Playwright WebKit, Chromium, or a Playwright websocket attach as Safari evidence.
`npm run test:e2e --prefix web` uses `playwright.config.ts` and is supporting
automation only.

Supporting automated WCAG checks remain:

```bash
npm run test:a11y --prefix web
```

axe-core / Vitest (T239) do not replace the two real-Safari cells. The manual
screen-reader procedure remains T245, with its execution handed off by T323. Playwright WebKit results from
`npm run test:e2e --prefix web` remain supporting only.

## Flows and pass conditions

For **each** of the two cells, the external Safari release operator MUST complete the Safari.app keyboard sequence
above. Record pass/fail **per flow** in `flows` as well as the overall `result`.
`tests/e2e/onboarding-online.spec.ts`, `tests/e2e/localization.spec.ts`, and
`tests/e2e/offline.spec.ts` start and assert against host-local `guided_server` and are
supporting automation only; do not treat them as these Safari cells.

| Flow | Keyboard evidence | Fail the flow when |
|------|-------------------|--------------------|
| `guided` | Keyboard completion of guided onboarding (Arabic locale) against the RC stack in Safari.app | Resolve is not guided, keyboard path cannot finish, or `GET /api/v1/language-profile` on the RC origin does not persist the saved set |
| `compact` | Keyboard compact completion with empty-advance error association (Hebrew locale) in Safari.app | Resolve is not `compact_language_profile_selector`, error summary is not focused, or compact save does not persist on the RC origin |
| `safe_fallback` | Keyboard Continue on `compatibility_fallback` in Safari.app | Resolve is not HTTP 406, Continue is not reachable by keyboard, or limited local fallback does not become active |

Also record pass/fail against:

- WCAG 2.2 AA automated checks report no applicable violation (FR-A11Y-001, T239);
- the entire flow works by keyboard with visible focus and no trap (FR-A11Y-002/003,
  AC-US5-001);
- step changes focus the heading and failed submit focuses a linked text error summary
  (FR-A11Y-003);
- every control exposes name, role, state, required state, selected value, and error
  association (FR-A11Y-004, AC-US5-002);
- Arabic and Hebrew preserve logical reading and focus order (AC-US5-003, T240);
- localized name/autonym, script and region distinctions, NFC, locale plural rules, and
  number formatting match fixtures (FR-A11Y-006..010, AC-US5-004, T240);
- language identity does not prevent completion;
- the session is real Safari on macOS, not Playwright WebKit (research.md §14).

A cell fails if any required flow fails, if the browser is not the identified Safari
Stable major, if the host is not macOS or an approved provider exposing Safari.app, or
if the RC image digest is missing or does not match `artifacts/security/image-digest.txt`.
`result` may be `pass` only when `flows.guided`, `flows.compact`, and `flows.safe_fallback`
are all `pass`.

## Result schema

The external Safari release operator MUST copy this schema into `artifacts/browser/safari-execution.md` and fill one
object per cell. Procedure templates with empty or `_unexecuted_` values are not
evidence.

### Required fields (external Safari execution)

| Field | Type | Rule |
|-------|--------|------|
| `product` | `safari` | Real Apple Safari; not Playwright WebKit |
| `major_slot` | `current-stable` \| `previous-stable` | Slot identified that day |
| `host_kind` | `macos` \| `approved-provider` | research.md §14 host |
| `provider_name` | string | `local-macos` when `host_kind` is `macos`; approved provider product name otherwise. Not WebKit or Playwright |
| `browser_name` | `Safari` \| `Apple Safari` | Exact Apple Safari product name from Safari → About Safari or the provider Safari.app capability. Not Chromium, Chrome, Edge, Firefox, WebKit, Playwright, Technology Preview, or any other product |
| `browser_version` | string | Exact version string including major.minor as reported by Safari → About Safari or the provider session |
| `os_name` | `macOS` | Safari host OS; not iOS, iPadOS, Linux, or Windows |
| `os_version` | string | Exact macOS version |
| `rc_image_digest` | string | Immutable digest; MUST equal `artifacts/security/image-digest.txt` |
| `fixture_version` | string | Catalogue / fixture set used (e.g. reviewed catalogue `v1` path and any locale fixture ids) |
| `executed_on` | string | ISO 8601 date of the run (`YYYY-MM-DD`) |
| `result` | `pass` \| `fail` | Overall cell result. `pass` only when every required flow passed |
| `flows` | object | Per-flow results. Required keys `guided`, `compact`, `safe_fallback`, each `pass` \| `fail` |
| `defects` | string[] | Linked defect identifiers; empty array only when `result` is `pass` and no defects were filed |
| `approved_exceptions` | string[] | Linked approved exception identifiers; empty array when none. An exception does not convert a missing cell into a pass |

### JSON Schema (Draft 2020-12)

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://lewo.local/schemas/browser/safari-execution-record.schema.json",
  "title": "Safari latest-two-major execution record",
  "type": "object",
  "additionalProperties": false,
  "required": [
    "schema_version",
    "procedure_ref",
    "rc_image_digest",
    "executed_on",
    "cells"
  ],
  "properties": {
    "schema_version": { "type": "string", "const": "safari-execution/1" },
    "procedure_ref": {
      "type": "string",
      "const": "artifacts/browser/safari-procedure.md"
    },
    "rc_image_digest": { "type": "string", "minLength": 7, "pattern": "^sha256:[0-9a-f]{64}$" },
    "executed_on": { "type": "string", "format": "date" },
    "cells": {
      "type": "array",
      "minItems": 2,
      "maxItems": 2,
      "items": { "$ref": "#/$defs/cell" },
      "allOf": [
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/safariCurrentStableCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/safariPreviousStableCell" },
          "minContains": 1,
          "maxContains": 1
        }
      ]
    }
  },
  "$defs": {
    "flowResult": { "type": "string", "enum": ["pass", "fail"] },
    "safariCurrentStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "safari" },
        "major_slot": { "const": "current-stable" }
      }
    },
    "safariPreviousStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "safari" },
        "major_slot": { "const": "previous-stable" }
      }
    },
    "cell": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "product",
        "major_slot",
        "host_kind",
        "provider_name",
        "browser_name",
        "browser_version",
        "os_name",
        "os_version",
        "rc_image_digest",
        "fixture_version",
        "executed_on",
        "result",
        "flows",
        "defects",
        "approved_exceptions"
      ],
      "properties": {
        "product": { "type": "string", "enum": ["safari"] },
        "major_slot": {
          "type": "string",
          "enum": ["current-stable", "previous-stable"]
        },
        "host_kind": {
          "type": "string",
          "enum": ["macos", "approved-provider"]
        },
        "provider_name": { "type": "string", "minLength": 1 },
        "browser_name": {
          "type": "string",
          "enum": ["Safari", "Apple Safari"]
        },
        "browser_version": { "type": "string", "minLength": 1 },
        "os_name": { "type": "string", "const": "macOS" },
        "os_version": { "type": "string", "minLength": 1 },
        "rc_image_digest": {
          "type": "string",
          "minLength": 7,
          "pattern": "^sha256:[0-9a-f]{64}$"
        },
        "fixture_version": { "type": "string", "minLength": 1 },
        "executed_on": { "type": "string", "format": "date" },
        "result": { "type": "string", "enum": ["pass", "fail"] },
        "flows": {
          "type": "object",
          "additionalProperties": false,
          "required": ["guided", "compact", "safe_fallback"],
          "properties": {
            "guided": { "$ref": "#/$defs/flowResult" },
            "compact": { "$ref": "#/$defs/flowResult" },
            "safe_fallback": { "$ref": "#/$defs/flowResult" }
          }
        },
        "defects": {
          "type": "array",
          "items": { "type": "string", "minLength": 1 }
        },
        "approved_exceptions": {
          "type": "array",
          "items": { "type": "string", "minLength": 1 }
        }
      },
      "allOf": [
        {
          "if": {
            "type": "object",
            "properties": {
              "result": { "const": "pass" }
            },
            "required": ["result"]
          },
          "then": {
            "type": "object",
            "properties": {
              "flows": {
                "type": "object",
                "properties": {
                  "guided": { "const": "pass" },
                  "compact": { "const": "pass" },
                  "safe_fallback": { "const": "pass" }
                }
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "flows": {
                "type": "object",
                "properties": {
                  "guided": { "const": "pass" },
                  "compact": { "const": "pass" },
                  "safe_fallback": { "const": "pass" }
                },
                "required": ["guided", "compact", "safe_fallback"]
              }
            },
            "required": ["flows"]
          },
          "then": {
            "type": "object",
            "properties": {
              "result": { "const": "pass" }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "host_kind": { "const": "macos" }
            },
            "required": ["host_kind"]
          },
          "then": {
            "type": "object",
            "properties": {
              "provider_name": { "const": "local-macos" }
            }
          }
        }
      ]
    }
  }
}
```

The two `cells` entries MUST be the product-slot pairs
`safari × {current-stable, previous-stable}` with no duplicates.
The schema `contains`/`minContains`/`maxContains` constraints above reject missing or
duplicate product-slot pairs. Overall `result` is `pass` **if and only if**
`flows.guided`, `flows.compact`, and `flows.safe_fallback` are all `pass`.
`browser_name` is constrained to `Safari` or `Apple Safari`; Chromium, Chrome, Edge,
Firefox, WebKit, Playwright, Technology Preview, and any other product name are not
valid Safari evidence.

The external Safari release operator MUST validate a filled record with the companion validator
`validateSafariExecutionRecord` in `web/safari-execution-record.ts` before
treating it as evidence. That validator compiles this schema and additionally requires
every cell `rc_image_digest` to equal the top-level `rc_image_digest` when both are
present, requires `browser_name` to be real Apple Safari, and rejects WebKit/Playwright
provider names. JSON Schema Draft 2020-12 cannot express that parent/child digest
equality or case-insensitive product bans without non-standard keywords.

### Markdown execution table (copy during external Safari execution)

Fill only after the RC image exists. Values shown here are schema placeholders.

| product | major_slot | host_kind | provider_name | browser_name | browser_version | os_name | os_version | rc_image_digest | fixture_version | executed_on | guided | compact | safe_fallback | result | defects | approved_exceptions |
|---------|------------|-----------|---------------|--------------|-----------------|---------|------------|-----------------|-----------------|-------------|--------|---------|---------------|--------|---------|---------------------|
| safari | current-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | macOS | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| safari | previous-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | macOS | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |

## Non-claims

- This document does not record a browser/version, OS, digest, fixture, date, or
  pass/fail from a real run.
- Playwright Chromium, Firefox, and WebKit results are not Safari latest-two-major
  evidence. Playwright WebKit remains supporting only (T241, research.md §14).
- Playwright is not a Safari execution route. This procedure does not provide an
  isolated Playwright Safari config, websocket attach, or `safari-rc.spec.ts`.
- Neighboring procedure files (`chrome-edge-procedure.md`, `firefox-procedure.md`,
  `assistive-technology-procedure.md`) and execution files (`safari-execution.md`,
  `browser-matrix-gate.md`) are not created by T244.
- T222/T240 host-local `guided_server` suites are not Safari RC evidence.
