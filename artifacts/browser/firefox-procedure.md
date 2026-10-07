# Firefox latest-two-major evidence procedure

**Feature**: `001-language-profile-onboarding`
**Task**: T243
**Date**: 2026-09-10
**Status**: **Procedure and result schema only — not execution evidence**

This document prepares the real Mozilla Firefox evidence procedure and the result schema
required by FR-A11Y-011 and CL-002. Execution records are produced only after the
release-candidate (RC) image exists (T297) and MUST be written to
`artifacts/browser/firefox-execution.md` by T321. This file MUST NOT be treated as a
pass, a browser-matrix gate, or a substitute for those execution records (T328 MUST NOT
accept procedure templates alone).

## Evidence role

| Surface | Evidence role |
|---------|----------------|
| Real Mozilla Firefox, latest two **stable** majors | Required release evidence (this procedure; T321 executes) |
| Playwright bundled Firefox (`web/playwright.config.ts` project `firefox`) | Supporting automation only (T241). Not the real Firefox majors. |
| Playwright `channel` omitted / default Firefox download | Supporting automation only. MUST NOT be recorded as Firefox latest-two-major evidence. |
| Playwright `moz-firefox` without `executablePath` | Supporting/protocol-only. Not a CL-002 Stable major unless `executablePath` binds the identified Rapid Release binary. |
| Real Google Chrome / Microsoft Edge | Out of scope here (T242 / T320). |
| Playwright Chromium / WebKit projects | Out of scope here. WebKit is not Safari (T244). |
| Assistive-technology matrix | Out of scope here (T245 / T323) |

T241 registers Chromium, Firefox, and WebKit as `supporting-automation-only` and MUST NOT
gain named `firefox-current-stable` / `firefox-previous-stable` release-evidence projects.
T321 MUST launch real Mozilla Firefox binaries through the isolated config
`web/playwright.firefox.rc.config.ts` (`use.channel = "moz-firefox"` WebDriver BiDi plus
`use.launchOptions.executablePath` for **both** slots, plus RC `baseURL` / `webServer`)
without changing that supporting project list.
Playwright does **not** provide a branded Firefox product `use.channel` equivalent to
Chrome's `chrome` or Edge's `msedge` that locates an installed Stable binary; omitting
`executablePath` launches Playwright's bundled Firefox, which is not a CL-002 stable
major. Playwright 1.61's default `firefox` browser type injects `-juggler-pipe`, which
stock Mozilla Firefox does not speak, so the isolated factory sets
`use.channel = "moz-firefox"` as the WebDriver BiDi protocol selector while
`executablePath` still binds the identified Rapid Release binary. That channel is not
a T241 supporting project. Playwright's test CLI does not accept `--channel` or
`--executablePath`; those are launch/configuration options on the isolated config, not
`npx playwright test` flags.

## Scope

Cover **two** cells. Firefox majors are recorded independently of Chrome or Edge.

| Product | Slot | Meaning |
|---------|------|---------|
| Mozilla Firefox | `current-stable` | Highest shipping **stable** Rapid Release major at execution date |
| Mozilla Firefox | `previous-stable` | Immediately prior **stable** Rapid Release major |

Beta, Developer Edition, Nightly, ESR, and Playwright-packaged Firefox are not slots.
A cell is incomplete until every required result-schema field below is filled with values
observed at execution time.

Chrome, Edge, Safari, and AT procedures are neighboring tasks and are not authored here.

## Preconditions (execution is T321)

Do **not** execute this procedure until all of the following exist:

1. Immutable RC image digest recorded at `artifacts/security/image-digest.txt` (T297).
2. Same-origin RC stack serving the production Vue build and `api_runtime` from that
   digest. This is the only HTTP origin under test.
3. Bounded synthetic identity fixtures loaded **into that RC stack** (non-production
   `identity_access` principals). Never use production Firebase credentials, signing keys,
   identity data, or backups (`quickstart.md` Prerequisites).
4. Exact Mozilla Firefox binaries for the two cells above, installed or pinned on the test
   host or approved provider. Default Playwright Firefox is not a valid binary.

Until those exist, leave execution fields unfilled. Unfilled fields are not a pass.

Host-local `cargo run -p api_runtime --bin guided_server` (T222/T240) is **not** the RC
stack. T321 MUST NOT start it, MUST NOT bind a disposable backend to `127.0.0.1:8080`
for this evidence, and MUST NOT assert persisted state from that helper. Playwright
MUST NOT `route.fulfill` ScreenDocument or mutation responses; the RC `api_runtime`
issues them.

## Identify latest two stable majors

Record the identification date (`executed_on`) before installing binaries. Majors are
those current **on that date**, not the date this procedure was authored.

1. **Firefox current-stable**: read the current Rapid Release Stable major from Mozilla’s
   Firefox Stable channel (vendor release calendar / product-details, then confirm on the
   installed binary via `about:support` or `firefox --version`).
2. **Firefox previous-stable**: the Rapid Release Stable major immediately below
   current-stable. Obtain a matching **Mozilla Firefox** binary for that major. Do not
   substitute Playwright-packaged Firefox, Firefox ESR, Beta, Developer Edition, or
   Nightly.

Reject a cell when:

- the binary product name is Firefox ESR, Firefox Nightly, Firefox Beta, Firefox Developer
  Edition, Chromium, Chrome, Edge, Playwright, WebKit, or Safari;
- the recorded major is not one of the two Rapid Release Stable majors identified that day;
- only one major is present;
- `executablePath` is omitted so Playwright bundled Firefox runs instead.

## Bind Playwright to real Firefox

From `web/`, invoke the RC browser-matrix spec
`tests/browser-matrix/firefox-rc.spec.ts` against each binary through the isolated
config `playwright.firefox.rc.config.ts`. That spec covers guided, compact, and
safe-fallback (plus script/region localization) on the RC origin. Do **not** select
`tests/e2e/onboarding-online.spec.ts`, `tests/e2e/localization.spec.ts`, or
`tests/e2e/offline.spec.ts`: those suites start and assert against host-local
`guided_server` and are supporting automation only.

Do not add release-evidence projects to `playwright.config.ts`. Do not pass
`--channel`, `--executablePath`, or `--browser` to `npx playwright test`: `--channel`
/ `--executablePath` are not test-runner flags, and `--browser firefox` selects bundled
Playwright Firefox, which is not a CL-002 stable major.

The isolated config (factory: `web/firefox-rc-playwright.ts`) sets
`testDir` to `./tests/browser-matrix` and `testMatch` to `firefox-rc.spec.ts`.
It registers **one** release-evidence project per invocation, selected by
`LEWO_FIREFOX_CELL`:

| Cell (`LEWO_FIREFOX_CELL` and `--project`) | Launch binding |
|---------------------------------------------|----------------|
| `firefox-current-stable` | `use.channel = "moz-firefox"` (WebDriver BiDi protocol selector for stock Mozilla Firefox; not a branded product lookup) plus `use.launchOptions.executablePath = LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE` plus Playwright Desktop Firefox viewport/input defaults. **do not** set `userAgent`. The launched Firefox binary's native user agent MUST be preserved so pages and capability detection observe that Stable major, not Playwright's bundled Firefox. |
| `firefox-previous-stable` | `use.channel = "moz-firefox"` (same WebDriver BiDi selector) plus `use.launchOptions.executablePath = LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE`. Same Firefox native-user-agent rule as `firefox-current-stable`. |

It also sets `use.baseURL` and `webServer.url` to `LEWO_RC_ORIGIN` and
`webServer.command` to `LEWO_RC_WEBSERVER_COMMAND`. It rejects Vite `npm run dev` and
the T194 loopback origin `http://127.0.0.1:5173`. `reuseExistingServer` is true so an
already-listening RC stack is reused; if the origin is already up, T321 MAY set
`LEWO_RC_WEBSERVER_COMMAND=true` (POSIX). The command MUST still start or reuse the
production Vue build plus `api_runtime` from the T297 digest, never Vite.

T321 fills the RC origin, webServer command, both major paths, and synthetic
fixture tokens after the RC image exists. Placeholders below are not a pass.

### RC fixture and auth setup

T321 MUST load four bounded synthetic bearers into the **running RC stack** so one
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
| Safe fallback | `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | The shared RC spec changes only the outgoing, contract-valid `documentSchemaVersions` capability to an unsupported version (it never fulfills a response). The same resolve path must then return a genuine HTTP 406 `screen_compatibility_unavailable` from `api_runtime`, so the client enters `compatibility_fallback`. |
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

Two cells (exact T321 commands). Replace both major paths with the binaries
identified above. `LEWO_FIREFOX_CELL` MUST equal `--project`.

Cell `firefox` × `current-stable`:

```bash
LEWO_FIREFOX_CELL=firefox-current-stable \
  LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE=/path/to/mozilla-firefox-current-major \
  npx playwright test --config=playwright.firefox.rc.config.ts \
  --project=firefox-current-stable \
  tests/browser-matrix/firefox-rc.spec.ts
```

Cell `firefox` × `previous-stable`:

```bash
LEWO_FIREFOX_CELL=firefox-previous-stable \
  LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE=/path/to/mozilla-firefox-previous-major \
  npx playwright test --config=playwright.firefox.rc.config.ts \
  --project=firefox-previous-stable \
  tests/browser-matrix/firefox-rc.spec.ts
```

`npm run test:e2e:browser-matrix --prefix web` is the quickstart §9 script name; this
task does not create that script. If that script exists at T321, it MUST still bind
the two real Firefox slots through this isolated config (or an equivalent launcher
that sets the same `executablePath` / `moz-firefox` / RC origin fields) and MUST NOT use
bundled Playwright Firefox as Firefox evidence. `npm run test:e2e --prefix web` uses
`playwright.config.ts` and is supporting automation only.

Supporting automated WCAG checks remain:

```bash
npm run test:a11y --prefix web
```

axe-core / Vitest (T239) do not replace the two real-Firefox cells. Manual
screen-reader evidence remains T245.

## Flows and pass conditions

For **each** of the two cells, T321 MUST run `tests/browser-matrix/firefox-rc.spec.ts`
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
- language identity does not prevent completion.

A cell fails if any required flow fails, if the binary is not the identified Stable
major, or if the RC image digest is missing or does not match `artifacts/security/image-digest.txt`.
`result` may be `pass` only when `flows.guided`, `flows.compact`, and `flows.safe_fallback`
are all `pass`.

## Result schema

T321 MUST copy this schema into `artifacts/browser/firefox-execution.md` and fill one
object per cell. Procedure templates with empty or `_unexecuted_` values are not
evidence.

### Required fields (T321)

| Field | Type | Rule |
|-------|--------|------|
| `product` | `firefox` | Real Mozilla Firefox; not Playwright bundled Firefox |
| `major_slot` | `current-stable` \| `previous-stable` | Slot identified that day |
| `browser_name` | string | Exact product name from the binary (e.g. `Mozilla Firefox`) |
| `browser_version` | string | Exact version string including major.minor.patch as reported by the binary |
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
  "$id": "https://lewo.local/schemas/browser/firefox-execution-record.schema.json",
  "title": "Firefox latest-two-major execution record",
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
    "schema_version": { "type": "string", "const": "firefox-execution/1" },
    "procedure_ref": {
      "type": "string",
      "const": "artifacts/browser/firefox-procedure.md"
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
          "contains": { "$ref": "#/$defs/firefoxCurrentStableCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/firefoxPreviousStableCell" },
          "minContains": 1,
          "maxContains": 1
        }
      ]
    }
  },
  "$defs": {
    "flowResult": { "type": "string", "enum": ["pass", "fail"] },
    "firefoxCurrentStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "firefox" },
        "major_slot": { "const": "current-stable" }
      }
    },
    "firefoxPreviousStableCell": {
      "type": "object",
      "required": ["product", "major_slot"],
      "properties": {
        "product": { "const": "firefox" },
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
        "product": { "type": "string", "enum": ["firefox"] },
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

The two `cells` entries MUST be the product-slot pairs
`firefox × {current-stable, previous-stable}` with no duplicates.
The schema `contains`/`minContains`/`maxContains` constraints above reject missing or
duplicate product-slot pairs. Overall `result` is `pass` **if and only if**
`flows.guided`, `flows.compact`, and `flows.safe_fallback` are all `pass`.

T321 MUST validate a filled record with the companion validator
`validateFirefoxExecutionRecord` in `web/firefox-execution-record.ts` before
treating it as evidence. That validator compiles this schema and additionally requires
every cell `rc_image_digest` to equal the top-level `rc_image_digest` when both are
present. JSON Schema Draft 2020-12 cannot express that parent/child equality without
non-standard keywords.

### Markdown execution table (copy to T321)

Fill only after the RC image exists. Values shown here are schema placeholders.

| product | major_slot | browser_name | browser_version | os_name | os_version | rc_image_digest | fixture_version | executed_on | guided | compact | safe_fallback | result | defects | approved_exceptions |
|---------|------------|--------------|-----------------|---------|------------|-----------------|-----------------|-------------|--------|---------|---------------|--------|---------|---------------------|
| firefox | current-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| firefox | previous-stable | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |

## Non-claims

- This document does not record a browser/version, OS, digest, fixture, date, or
  pass/fail from a real run.
- Playwright Chromium, bundled Firefox, and WebKit results are not Firefox latest-two-major
  evidence.
- Neighboring procedure files (`chrome-edge-procedure.md`, `safari-procedure.md`,
  `assistive-technology-procedure.md`) and execution files (`firefox-execution.md`,
  `browser-matrix-gate.md`) are not created by T243.
- T222/T240 host-local `guided_server` suites are not Firefox RC evidence.
