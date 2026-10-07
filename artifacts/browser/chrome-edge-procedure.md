# Chrome and Edge latest-two-major evidence procedure

**Feature**: `001-language-profile-onboarding`
**Task**: T242
**Date**: 2026-09-10
**Status**: **Procedure and result schema only — not execution evidence**

This document prepares the real Google Chrome and Microsoft Edge evidence procedure and
the result schema required by FR-A11Y-011, CL-002, and RISK-015. Execution records are
produced only after the release-candidate (RC) image exists (T297) and MUST be written
to `artifacts/browser/chrome-edge-execution.md` by T320. This file MUST NOT be treated as
a pass, a browser-matrix gate, or a substitute for those execution records (T328 MUST NOT
accept procedure templates alone).

## Evidence role

| Surface | Evidence role |
|---------|----------------|
| Real Google Chrome, latest two **stable** majors | Required release evidence (this procedure; T320 executes) |
| Real Microsoft Edge, latest two **stable** majors | Required release evidence (this procedure; T320 executes) |
| Playwright bundled Chromium (`web/playwright.config.ts` project `chromium`) | Supporting automation only (T241). Not Chrome. Not Edge. |
| Playwright `channel` omitted / default Chromium download | Supporting automation only. MUST NOT be recorded as Chrome or Edge. |
| Playwright Firefox / WebKit projects | Out of scope here (T243 / T244). WebKit is not Safari. |
| Assistive-technology matrix | Out of scope here (T245 / T323) |

T241 registers Chromium, Firefox, and WebKit as `supporting-automation-only` and MUST NOT
gain named `chrome` / `msedge` release-evidence projects. T320 MUST launch real Chrome and
Edge binaries through the isolated config `web/playwright.chrome-edge.rc.config.ts`
(`use.channel` or `use.launchOptions.executablePath`, plus RC `baseURL` / `webServer`)
without changing that supporting project list. Playwright's test CLI does not accept
`--channel` or `--executablePath`; those are launch/configuration options on the isolated
config, not `npx playwright test` flags.

## Scope

Cover **four** cells. Chrome majors and Edge majors are recorded independently even when
Chromium major numbers coincide.

| Product | Slot | Meaning |
|---------|------|---------|
| Google Chrome | `current-stable` | Highest shipping **stable** major at execution date |
| Google Chrome | `previous-stable` | Immediately prior **stable** major |
| Microsoft Edge | `current-stable` | Highest shipping **stable** major at execution date |
| Microsoft Edge | `previous-stable` | Immediately prior **stable** major |

Beta, Dev, Canary, Extended Stable, and Playwright-packaged browsers are not slots.
A cell is incomplete until every required result-schema field below is filled with values
observed at execution time.

Firefox, Safari, and AT procedures are neighboring tasks and are not authored here.

## Preconditions (execution is T320)

Do **not** execute this procedure until all of the following exist:

1. Immutable RC image digest recorded at `artifacts/security/image-digest.txt` (T297).
2. Same-origin RC stack serving the production Vue build (T232 service-worker wiring) and
   `api_runtime` from that digest. This is the only HTTP origin under test.
3. Bounded synthetic identity fixtures loaded **into that RC stack** (non-production
   `identity_access` principals). Never use production Firebase credentials, signing keys,
   identity data, or backups (`quickstart.md` Prerequisites).
4. Exact browser binaries for the four cells above, installed or pinned on the test host
   or approved provider. Default Playwright Chromium is not a valid binary.

Until those exist, leave execution fields unfilled. Unfilled fields are not a pass.

Host-local `cargo run -p api_runtime --bin guided_server` (T222/T240) is **not** the RC
stack. T320 MUST NOT start it, MUST NOT bind a disposable backend to `127.0.0.1:8080`
for this evidence, and MUST NOT assert persisted state from that helper. Playwright
MUST NOT `route.fulfill` ScreenDocument or mutation responses; the RC `api_runtime`
issues them.

## Identify latest two stable majors

Record the identification date (`executed_on`) before installing binaries. Majors are
those current **on that date**, not the date this procedure was authored.

1. **Chrome current-stable**: read the current Stable major from Google Chrome’s Stable
   channel (vendor release calendar / ChromiumDash Stable, then confirm on the installed
   binary via `chrome://version` or the equivalent `--version` output).
2. **Chrome previous-stable**: the Stable major immediately below current-stable. Obtain a
   matching **Google Chrome** or **Chrome for Testing** binary for that major. Do not
   substitute Chromium-for-Testing labeled only as Chromium.
3. **Edge current-stable**: read the current Microsoft Edge Stable major from Microsoft’s
   Edge Stable channel, then confirm on the installed binary via `edge://version` or
   `msedge --version`.
4. **Edge previous-stable**: the Edge Stable major immediately below current-stable. Obtain
   a matching **Microsoft Edge** binary for that major.

Reject a cell when:

- the binary product name is Chromium, Playwright, WebKit, or Firefox;
- the recorded major is not one of the two Stable majors identified that day;
- Chrome evidence is copied from an Edge version string, or the reverse;
- only one major per product is present.

## Bind Playwright to real Chrome and Edge

From `web/`, invoke the RC browser-matrix spec
`tests/browser-matrix/chrome-edge-rc.spec.ts` against each binary through the isolated
config `playwright.chrome-edge.rc.config.ts`. That spec covers guided, compact, and
safe-fallback (plus script/region localization) on the RC origin. Do **not** select
`tests/e2e/onboarding-online.spec.ts`, `tests/e2e/localization.spec.ts`, or
`tests/e2e/offline.spec.ts`: those suites start and assert against host-local
`guided_server` and are supporting automation only.

Do not add release-evidence projects to `playwright.config.ts`. Do not pass
`--channel`, `--executablePath`, or `--browser` to `npx playwright test`: `--channel`
/ `--executablePath` are not test-runner flags, and `--browser chromium` selects bundled
Chromium, which is not Chrome or Edge.

The isolated config (factory: `web/chrome-edge-rc-playwright.ts`) sets
`testDir` to `./tests/browser-matrix` and `testMatch` to `chrome-edge-rc.spec.ts`.
It registers **one** release-evidence project per invocation, selected by
`LEWO_CHROME_EDGE_CELL`:

| Cell (`LEWO_CHROME_EDGE_CELL` and `--project`) | Launch binding |
|---------------------------------------------|----------------|
| `chrome-current-stable` | `use.channel = "chrome"` (installed Google Chrome Stable) plus Playwright Desktop Chrome context |
| `chrome-previous-stable` | `use.launchOptions.executablePath = LEWO_CHROME_PREVIOUS_MAJOR_EXECUTABLE` (no `channel`) plus Playwright Desktop Chrome context |
| `edge-current-stable` | `use.channel = "msedge"` (installed Microsoft Edge Stable). Neutral desktop context only: **do not** spread `devices["Desktop Chrome"]`, and **do not** set `userAgent`. The launched Edge binary's native user agent MUST be preserved so pages and capability detection observe Microsoft Edge, not Chrome. |
| `edge-previous-stable` | `use.launchOptions.executablePath = LEWO_EDGE_PREVIOUS_MAJOR_EXECUTABLE` (no `channel`). Same Edge native-user-agent rule as `edge-current-stable`. |

It also sets `use.baseURL` and `webServer.url` to `LEWO_RC_ORIGIN` and
`webServer.command` to `LEWO_RC_WEBSERVER_COMMAND`. It rejects Vite `npm run dev` and
the T194 loopback origin `http://127.0.0.1:5173`. `reuseExistingServer` is true so an
already-listening RC stack is reused; if the origin is already up, T320 MAY set
`LEWO_RC_WEBSERVER_COMMAND=true` (POSIX). The command MUST still start or reuse the
production Vue build plus `api_runtime` from the T297 digest (T232 service-worker
wiring), never Vite.

T320 fills the RC origin, webServer command, previous-major paths, and synthetic
fixture tokens after the RC image exists. Placeholders below are not a pass.

### RC fixture and auth setup

T320 MUST load four bounded synthetic bearers into the **running RC stack** so one
Playwright process can complete all required journeys without resetting the process
between tests. The production Vue build receives each bearer only through Playwright
`addInitScript` of `__LEWO_EXPLICIT_AUTH_COMPOSITION__` (`kind: "test"`). Do not pass
tokens via Vite mode, public env, query parameters, or storage. Do not use
production Firebase. Do not reuse `LEWO_GUIDED_TEST_BEARER` from host-local
`guided_server` unless that exact bearer is one of the RC stack's synthetic
principals **and** the other three RC identities still exist in the same stack
(`guided_server`'s single-bearer verifier cannot cover compact and safe-fallback).

| Journey | Env | RC stack MUST do for that principal |
|---------|-----|--------------------------------------|
| Guided | `LEWO_RC_SYNTHETIC_TOKEN_GUIDED` | `POST /api/v1/onboarding/screen-documents:resolve` returns HTTP 200 whose required component is guided (`role_explanation` then `language_role_selector`). Playwright locale `ar`. |
| Compact | `LEWO_RC_SYNTHETIC_TOKEN_COMPACT` | Same resolve path returns HTTP 200 whose required component is `compact_language_profile_selector`. Playwright locale `he`. Provision via sticky compact assignment (or equivalent RC fixture), not by fulfilling the document in Playwright. |
| Safe fallback | `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | The RC spec changes only the outgoing, contract-valid `documentSchemaVersions` capability to an unsupported version (it never fulfills a response). The same resolve path must then return a genuine HTTP 406 `screen_compatibility_unavailable` from `api_runtime`, so the client enters `compatibility_fallback`. |
| Script/region | `LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION` | Separate unused guided principal so script/region save cannot collide with the Arabic guided completion. Locale `en`. |

Tokens MUST NOT appear in logs, reports, or committed files. Persistence checks use
same-origin `GET /api/v1/language-profile` with the same bearer.

Shared RC environment (export once per host session):

```bash
cd web
export LEWO_RC_ORIGIN='<rc-same-origin-url>'
export LEWO_RC_WEBSERVER_COMMAND='<rc-stack-start-or-true-if-already-listening>'
export LEWO_RC_SYNTHETIC_TOKEN_GUIDED='<bounded-synthetic-guided-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_COMPACT='<bounded-synthetic-compact-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK='<bounded-synthetic-safe-fallback-bearer>'
export LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION='<bounded-synthetic-localization-bearer>'
```

Four cells (exact T320 commands). Replace previous-major paths with the binaries
identified above. `LEWO_CHROME_EDGE_CELL` MUST equal `--project`.

Cell `chrome` × `current-stable`:

```bash
LEWO_CHROME_EDGE_CELL=chrome-current-stable \
  npx playwright test --config=playwright.chrome-edge.rc.config.ts \
  --project=chrome-current-stable \
  tests/browser-matrix/chrome-edge-rc.spec.ts
```

Cell `chrome` × `previous-stable`:

```bash
LEWO_CHROME_EDGE_CELL=chrome-previous-stable \
  LEWO_CHROME_PREVIOUS_MAJOR_EXECUTABLE=/path/to/google-chrome-previous-major \
  npx playwright test --config=playwright.chrome-edge.rc.config.ts \
  --project=chrome-previous-stable \
  tests/browser-matrix/chrome-edge-rc.spec.ts
```

Cell `edge` × `current-stable`:

```bash
LEWO_CHROME_EDGE_CELL=edge-current-stable \
  npx playwright test --config=playwright.chrome-edge.rc.config.ts \
  --project=edge-current-stable \
  tests/browser-matrix/chrome-edge-rc.spec.ts
```

Cell `edge` × `previous-stable`:

```bash
LEWO_CHROME_EDGE_CELL=edge-previous-stable \
  LEWO_EDGE_PREVIOUS_MAJOR_EXECUTABLE=/path/to/microsoft-edge-previous-major \
  npx playwright test --config=playwright.chrome-edge.rc.config.ts \
  --project=edge-previous-stable \
  tests/browser-matrix/chrome-edge-rc.spec.ts
```

`npm run test:e2e:browser-matrix --prefix web` is the quickstart §9 script name; this
task does not create that script. If that script exists at T320, it MUST still bind
the four real Chrome/Edge slots through this isolated config (or an equivalent launcher
that sets the same `use.channel` / `executablePath` / RC origin fields) and MUST NOT use
bundled Chromium as Chrome or Edge evidence. `npm run test:e2e --prefix web` uses
`playwright.config.ts` and is supporting automation only.

Supporting automated WCAG checks remain:

```bash
npm run test:a11y --prefix web
```

axe-core / Vitest (T239) do not replace the four real-browser cells. Manual
screen-reader evidence remains T245.

## Flows and pass conditions

For **each** of the four cells, T320 MUST run `tests/browser-matrix/chrome-edge-rc.spec.ts`
(commands above). That spec is the executable coverage for guided, compact, and safe
fallback (`quickstart.md` §9). Record pass/fail **per flow** in `flows` as well as the
overall `result`.

| Flow | Spec evidence | Fail the flow when |
|------|----------------|--------------------|
| `guided` | Keyboard completion of guided onboarding (Arabic locale) against the RC stack | Resolve is not guided, keyboard path cannot finish, or `GET /api/v1/language-profile` on the RC origin does not persist the saved set |
| `compact` | Keyboard compact completion with empty-advance error association (Hebrew locale) | Resolve is not `compact_language_profile_selector`, error summary is not focused, or compact save does not persist on the RC origin |
| `safe_fallback` | Keyboard Continue on `compatibility_fallback` | Resolve is not HTTP 406, Continue is not reachable by keyboard, or limited local fallback does not become active |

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
- language identity does not prevent completion (RISK-015).

A cell fails if any required flow fails, if the binary is not the identified Stable
major, or if the RC image digest is missing or does not match `artifacts/security/image-digest.txt`.
`result` may be `pass` only when `flows.guided`, `flows.compact`, and `flows.safe_fallback`
are all `pass`.

## Result schema

T320 MUST copy this schema into `artifacts/browser/chrome-edge-execution.md` and fill one
object per cell. Procedure templates with empty or `_unexecuted_` values are not
evidence.

### Required fields (T320)

| Field | Type | Rule |
|-------|--------|------|
| `product` | `chrome` \| `edge` | Real product; not `chromium` |
| `major_slot` | `current-stable` \| `previous-stable` | Slot identified that day |
| `browser_name` | string | Exact product name from the binary (e.g. `Google Chrome`, `Microsoft Edge`) |
| `browser_version` | string | Exact version string including major.minor.build.patch as reported by the binary |
| `os_name` | string | Exact OS family (e.g. `Windows`, `macOS`, `Linux`) |
| `os_version` | string | Exact OS version |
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
  "$id": "https://lewo.local/schemas/browser/chrome-edge-execution-record.schema.json",
  "title": "Chrome and Edge latest-two-major execution record",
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
    "schema_version": { "type": "string", "const": "chrome-edge-execution/1" },
    "procedure_ref": {
      "type": "string",
      "const": "artifacts/browser/chrome-edge-procedure.md"
    },
    "rc_image_digest": { "type": "string", "minLength": 7, "pattern": "^sha256:[0-9a-f]{64}$" },
    "executed_on": { "type": "string", "format": "date" },
    "cells": {
      "type": "array",
      "minItems": 4,
      "maxItems": 4,
      "items": { "$ref": "#/$defs/cell" },
      "allOf": [
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/chromeCurrentStableCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/chromePreviousStableCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/edgeCurrentStableCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/edgePreviousStableCell" },
          "minContains": 1,
          "maxContains": 1
        }
      ]
    }
  },
  "$defs": {
    "flowResult": { "type": "string", "enum": ["pass", "fail"] },
    "chromeCurrentStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "chrome" },
        "major_slot": { "const": "current-stable" }
      }
    },
    "chromePreviousStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "chrome" },
        "major_slot": { "const": "previous-stable" }
      }
    },
    "edgeCurrentStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "edge" },
        "major_slot": { "const": "current-stable" }
      }
    },
    "edgePreviousStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "edge" },
        "major_slot": { "const": "previous-stable" }
      }
    },
    "cell": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "product",
        "major_slot",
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
        "product": { "type": "string", "enum": ["chrome", "edge"] },
        "major_slot": {
          "type": "string",
          "enum": ["current-stable", "previous-stable"]
        },
        "browser_name": { "type": "string", "minLength": 1 },
        "browser_version": { "type": "string", "minLength": 1 },
        "os_name": { "type": "string", "minLength": 1 },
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
        }
      ]
    }
  }
}
```

The four `cells` entries MUST be the Cartesian product
`{chrome, edge} × {current-stable, previous-stable}` with no duplicates.
The schema `contains`/`minContains`/`maxContains` constraints above reject missing or
duplicate product-slot pairs. Overall `result` is `pass` **if and only if**
`flows.guided`, `flows.compact`, and `flows.safe_fallback` are all `pass`.

T320 MUST validate a filled record with the companion validator
`validateChromeEdgeExecutionRecord` in `web/chrome-edge-execution-record.ts` before
treating it as evidence. That validator compiles this schema and additionally requires
every cell `rc_image_digest` to equal the top-level `rc_image_digest` when both are
present. JSON Schema Draft 2020-12 cannot express that parent/child equality without
non-standard keywords.

### Markdown execution table (copy to T320)

Fill only after the RC image exists. Values shown here are schema placeholders.

| product | major_slot | browser_name | browser_version | os_name | os_version | rc_image_digest | fixture_version | executed_on | guided | compact | safe_fallback | result | defects | approved_exceptions |
|---------|------------|--------------|-----------------|---------|------------|-----------------|-----------------|-------------|--------|---------|---------------|--------|---------|---------------------|
| chrome | current-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| chrome | previous-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| edge | current-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| edge | previous-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |

## Non-claims

- This document does not record a browser/version, OS, digest, fixture, date, or
  pass/fail from a real run.
- Playwright Chromium, Firefox, and WebKit results are not Chrome or Edge latest-two-major
  evidence.
- Neighboring procedure files (`firefox-procedure.md`, `safari-procedure.md`,
  `assistive-technology-procedure.md`) and execution files (`chrome-edge-execution.md`,
  `browser-matrix-gate.md`) are not created by T242.
- T222/T240 host-local `guided_server` suites are not Chrome/Edge RC evidence.
