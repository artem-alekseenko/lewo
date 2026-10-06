# Assistive-technology evidence procedure

**Feature**: `001-language-profile-onboarding`
**Task**: T245
**Date**: 2026-09-10
**Status**: **Procedure and result schema only — not execution evidence**

This document prepares the recorded screen-reader matrix procedure and the result
schema required by FR-A11Y-002 through FR-A11Y-005, AC-US5-002, and
`quickstart.md` §9. Execution records are produced only after the release-candidate
(RC) image exists (T297) and MUST be written to
`artifacts/browser/assistive-technology-execution.md` by an external human release
operator after T323 records the manual-gate handoff. This file MUST NOT
be treated as a pass, a browser-matrix gate, or a substitute for those execution
records (T328 MUST NOT accept procedure templates alone).

Automated axe-core / Vitest checks (T239, `npm run test:a11y --prefix web`) do not
replace this matrix. Playwright Chromium, Firefox, and WebKit projects (T241) are
supporting automation only and MUST NOT be recorded as assistive-technology
evidence.

## Evidence role

| Surface | Evidence role |
|---------|----------------|
| Recorded screen-reader matrix below, driven by a human tester with the named AT in a real browser on the named OS, against the RC image | Required external release evidence (T323 records the handoff; an external human operator executes this procedure) |
| axe-core / Vitest `web/tests/accessibility/onboarding_a11y.test.ts` (T239) | Supporting automation only. Not screen-reader evidence. |
| Playwright bundled Chromium / Firefox / WebKit (`web/playwright.config.ts`) | Supporting automation only (T241). Not AT evidence. |
| Real Chrome / Edge / Firefox / Safari latest-two-major keyboard cells | Out of scope here (T242–T244 / T320–T321 plus the external Safari gate handed off by T322). Those cells do not record AT names. |

There is no Playwright Path A for this evidence. Screen readers require a real
interactive session. The external AT release operator MUST NOT drive these cells with `npx playwright test`,
MUST NOT use Playwright `addInitScript` as the AT session itself, and MUST NOT
treat a virtual buffer, headless browser, or axe-core report as a cell.

## Scope

This file **records** the approved screen-reader matrix referenced by AC-US5-002
and `quickstart.md` §9. It is not a Cartesian product of every CL-002 browser
major with every assistive technology. Latest-two-major browser evidence remains
T242–T244. Each AT cell records the **exact** browser name and version, OS name
and version, and AT name and version observed at execution time.

Cover **four** cells. Pairings are fixed; do not swap AT, browser, or OS across
cells.

| `cell_id` | AT product | Browser product | OS | Meaning |
|-----------|------------|-----------------|----|---------|
| `nvda-chrome-windows` | NVDA | Google Chrome | Windows | NVDA with real Google Chrome on Windows |
| `nvda-firefox-windows` | NVDA | Mozilla Firefox | Windows | NVDA with real Mozilla Firefox on Windows |
| `narrator-edge-windows` | Narrator | Microsoft Edge | Windows | Narrator with real Microsoft Edge on Windows |
| `voiceover-safari-macos` | VoiceOver | Safari | macOS | VoiceOver with real Safari.app on macOS |

JAWS, TalkBack, iOS VoiceOver, Orca, ChromeVox, and other ATs are not slots.
Beta, Dev, Canary, ESR, Safari Technology Preview, Playwright-packaged browsers,
and WebKit-in-Playwright are not slots. A cell is incomplete until every required
result-schema field below is filled with values observed at execution time.

Browser latest-two-major procedures are neighboring tasks and are not authored
here.

## Preconditions (external execution after the T323 handoff)

Do **not** execute this procedure until all of the following exist:

1. Immutable RC image digest recorded at `artifacts/security/image-digest.txt` (T297).
2. Same-origin RC stack serving the production Vue build (T232 service-worker wiring)
   and `api_runtime` from that digest. This is the only HTTP origin under test.
3. Bounded synthetic identity fixtures loaded **into that RC stack** (non-production
   `identity_access` principals). Never use production Firebase credentials, signing
   keys, identity data, or backups (`quickstart.md` Prerequisites).
4. Exact AT, browser, and OS for each cell above, installed on the test host or an
   approved provider that exposes the real AT and real browser (not a WebKit or
   Playwright substitute).

Until those exist, leave execution fields unfilled. Unfilled fields are not a pass.

Host-local `cargo run -p api_runtime --bin guided_server` (T222/T240) is **not**
the RC stack. The external AT release operator MUST NOT start it, MUST NOT bind a disposable backend to
`127.0.0.1:8080` for this evidence, and MUST NOT assert persisted state from that
helper. Playwright MUST NOT `route.fulfill` ScreenDocument or mutation responses;
the RC `api_runtime` issues them. Playwright MUST NOT be the driver for these
cells.

## Identify exact names and versions

Record the identification date (`executed_on`) before starting a cell. Names and
versions are those observed **on that date**, not the date this procedure was
authored. Every cell MUST record exact strings; family names without a version
(`Chrome`, `Windows`, `NVDA`) are incomplete.

For each cell, confirm:

1. **AT name and version** from the product's own About / Settings surface
   (NVDA Help → About; Windows Settings → Accessibility → Narrator together with
   the Narrator About UI; VoiceOver Utility / macOS VoiceOver About).
2. **Browser name and version** from the real product
   (`chrome://version`, `about:support`, `edge://version`, Safari → About Safari).
3. **OS name and version** from the host
   (Settings → System → About on Windows; About This Mac on macOS).

Reject a cell when:

- the AT name is Playwright, axe-core, WebKit, ChromeVox, JAWS, TalkBack, Orca,
  or any product other than the pairing table above;
- the browser name is Chromium, Playwright, WebKit, or a product other than the
  pairing table;
- the OS is not `Windows` for the three Windows cells, or not `macOS` for
  `voiceover-safari-macos`;
- iOS/iPadOS VoiceOver or Android TalkBack is used (native UI is out of scope);
- any of `at_name`, `at_version`, `browser_name`, `browser_version`, `os_name`,
  `os_version`, or `fixture_version` is missing, empty, whitespace-only, generic,
  or `_unexecuted_`;
- Playwright, a virtual buffer dump, or T239 axe-core output is used as the
  session.

## Execute with a real screen reader (manual)

The only executable route is a human tester using the named AT in the named real
browser on the named OS. There is no Playwright Path A for this evidence.

Do not add AT release-evidence projects to `playwright.config.ts`. Do not run
`npx playwright test` against these cells. `npm run test:e2e --prefix web` and
`npm run test:a11y --prefix web` remain supporting only.

### RC fixture and auth setup

The external AT release operator MUST load four bounded synthetic bearers into the **running RC stack** so
one AT session sequence can complete all required journeys without resetting the
RC process between flows. The production Vue build receives each bearer only
through the test-only composition hook `__LEWO_EXPLICIT_AUTH_COMPOSITION__`
(`kind: "test"`, `session.kind: "valid"`) **before** `web/src/main.ts` reads the
window seam. Do not pass tokens via Vite mode, public env, query parameters, or
storage. Do not use production Firebase. Do not reuse `LEWO_GUIDED_TEST_BEARER`
from host-local `guided_server` unless that exact bearer is one of the RC stack's
synthetic principals **and** the other three RC identities still exist in the
same stack (`guided_server`'s single-bearer verifier cannot cover compact and
safe-fallback).

The external AT release operator MAY use a document-start init equivalent of Playwright
`addInitScript` (DevTools local override, approved operator init, or equivalent)
that assigns the composition before the Vue bundle evaluates. That init is not
itself AT evidence. The tester then operates the real AT in that same session.

| Journey | Env | RC stack MUST do for that principal |
|---------|-----|--------------------------------------|
| Guided | `LEWO_RC_SYNTHETIC_TOKEN_GUIDED` | `POST /api/v1/onboarding/screen-documents:resolve` returns HTTP 200 whose required component is guided (`role_explanation` then `language_role_selector`). Presentation locale `ar`. |
| Compact | `LEWO_RC_SYNTHETIC_TOKEN_COMPACT` | Same resolve path returns HTTP 200 whose required component is `compact_language_profile_selector`. Presentation locale `he`. Provision via sticky compact assignment (or equivalent RC fixture), not by fulfilling the document in the browser. |
| Safe fallback | `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | Same resolve path returns HTTP 406 `screen_compatibility_unavailable` so the client enters `compatibility_fallback`. |
| Script/region | `LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION` | Separate unused guided principal so script/region save cannot collide with the Arabic guided completion. Locale `en`. |

Tokens MUST NOT appear in logs, reports, or committed files. Persistence checks
use same-origin `GET /api/v1/language-profile` with the same bearer.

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

`LEWO_RC_ORIGIN` MUST be the RC image same-origin URL, not Vite `npm run dev` and
not the T194 loopback origin `http://127.0.0.1:5173`. `LEWO_RC_WEBSERVER_COMMAND`
MUST start or reuse the production Vue build plus `api_runtime` from the T297
digest, never Vite. If the origin is already up, the external AT release operator MAY set
`LEWO_RC_WEBSERVER_COMMAND=true` (POSIX).

The external AT release operator fills the RC origin, webServer command, and synthetic fixture tokens after
the RC image exists. Placeholders below are not a pass. Do not commit provider
credentials or tokens.

### Per-cell sequence

Repeat the following on each of the four `cell_id` values. Do not run Playwright.

1. Start or reuse the RC stack (`LEWO_RC_WEBSERVER_COMMAND` against `LEWO_RC_ORIGIN`).
2. Confirm the host OS name and version for that cell.
3. Open the **real** browser named by the pairing (Safari.app for
   `voiceover-safari-macos`; not Technology Preview, not WebKit).
4. Confirm the browser About / version page reports the exact product name and
   version that will be recorded.
5. Start the named AT and confirm its About / Settings surface reports the exact
   AT name and version that will be recorded.
6. Inject the matching synthetic composition **before** Vue mounts, then load
   `LEWO_RC_ORIGIN`.
7. Complete the guided, compact, and safe-fallback flows below using the AT
   (keyboard / AT commands; no pointer-only path). Use the AT's focus / forms
   mode as required so controls are operable.

Cell `nvda-chrome-windows`: NVDA + Google Chrome on Windows.
Cell `nvda-firefox-windows`: NVDA + Mozilla Firefox on Windows.
Cell `narrator-edge-windows`: Narrator + Microsoft Edge on Windows.
Cell `voiceover-safari-macos`: VoiceOver + Safari.app on macOS (not iOS).

`npm run test:e2e:browser-matrix --prefix web` is the quickstart §9 script name;
the handoff task does not create that script. If that script exists at external
execution time, it MUST NOT
bind Playwright, WebKit, or axe-core as AT evidence.

Supporting automated WCAG checks remain:

```bash
npm run test:a11y --prefix web
```

axe-core / Vitest (T239) do not replace the four AT cells.

## Flows and pass conditions

For **each** of the four cells, the external AT release operator MUST complete the AT sequence above. Record
pass/fail **per flow** in `flows` as well as the overall `result`.
`tests/e2e/onboarding-online.spec.ts`, `tests/e2e/localization.spec.ts`, and
`tests/e2e/offline.spec.ts` start and assert against host-local `guided_server`
and are supporting automation only; do not treat them as these AT cells.

| Flow | AT evidence | Fail the flow when |
|------|-------------|--------------------|
| `guided` | AT + keyboard completion of guided onboarding (Arabic locale) against the RC stack. Every required control announces name, role, state, required state, and selected value. Step changes announce the focused heading. | Resolve is not guided, AT/keyboard path cannot finish, a control is silent or unnamed, a keyboard trap exists, or `GET /api/v1/language-profile` on the RC origin does not persist the saved set |
| `compact` | AT + keyboard compact completion (Hebrew locale), including empty-advance. Failed submit focuses a linked text error summary that is announced together with the affected language role. | Resolve is not `compact_language_profile_selector`, error summary is not focused or not announced, the language role is not identified in the error, error association is missing, or compact save does not persist on the RC origin |
| `safe_fallback` | AT + keyboard Continue on `compatibility_fallback`. Continue is named, operable, and announced. | Resolve is not HTTP 406, Continue is not reachable by AT/keyboard, Continue is unnamed, or limited local fallback does not become active |

Also record pass/fail against:

- the entire flow works by keyboard with the AT, with visible focus and no trap
  (FR-A11Y-002, FR-A11Y-003, AC-US5-001);
- step changes focus the heading and the AT announces that heading (FR-A11Y-003);
- a failed submit focuses a linked text error summary and the AT announces the
  error and the affected language role (FR-A11Y-003, FR-A11Y-005, US5 scenario 2);
- every required control exposes and the AT announces name, role, state, required
  state, selected value, and error association (FR-A11Y-004, AC-US5-002);
- validation errors use text, identify the language role, are programmatically
  associated, and are not color-only (FR-A11Y-005);
- WCAG 2.2 AA automated checks report no applicable violation (FR-A11Y-001, T239)
  as supporting evidence only — they do not pass a cell by themselves.

A cell fails if any required flow fails, if exact AT/browser/OS names or versions
are missing, if the pairing does not match `cell_id`, or if the RC image digest
is missing or does not match `artifacts/security/image-digest.txt`.
`result` may be `pass` only when `flows.guided`, `flows.compact`, and
`flows.safe_fallback` are all `pass`.

## Result schema

The external AT release operator MUST copy this schema into `artifacts/browser/assistive-technology-execution.md`
and fill one object per cell. Procedure templates with empty, whitespace-only, or
`_unexecuted_` values are not evidence.

### Required fields (external AT execution)

| Field | Type | Rule |
|-------|------|------|
| `cell_id` | `nvda-chrome-windows` \| `nvda-firefox-windows` \| `narrator-edge-windows` \| `voiceover-safari-macos` | Recorded matrix slot |
| `at_product` | `nvda` \| `narrator` \| `voiceover` | MUST match `cell_id` |
| `at_name` | string | Exact AT product name (`NVDA`; `Narrator` or `Microsoft Narrator`; `VoiceOver` or `macOS VoiceOver`) |
| `at_version` | string | Exact AT version from the product About / Settings surface. Empty, whitespace-only, `_unexecuted_`, and generic placeholders are not evidence |
| `browser_product` | `chrome` \| `firefox` \| `edge` \| `safari` | MUST match `cell_id` |
| `browser_name` | string | Exact browser product name (`Google Chrome`; `Mozilla Firefox`; `Microsoft Edge`; `Safari` or `Apple Safari`) |
| `browser_version` | string | Exact version string as reported by the binary. Empty, whitespace-only, `_unexecuted_`, and generic placeholders are not evidence |
| `os_name` | `Windows` \| `macOS` | MUST match `cell_id` (`Windows` for the three Windows cells; `macOS` for VoiceOver/Safari) |
| `os_version` | string | Exact OS version. Empty, whitespace-only, `_unexecuted_`, and generic placeholders are not evidence |
| `rc_image_digest` | string | Immutable digest; MUST equal `artifacts/security/image-digest.txt` |
| `fixture_version` | string | Exact catalogue / fixture set used (e.g. reviewed catalogue `v1` path and any locale fixture ids). Empty, whitespace-only, `_unexecuted_`, and generic placeholders are not evidence |
| `executed_on` | string | ISO 8601 date of the run (`YYYY-MM-DD`) |
| `result` | `pass` \| `fail` | Overall cell result. `pass` only when every required flow passed |
| `flows` | object | Per-flow results. Required keys `guided`, `compact`, `safe_fallback`, each `pass` \| `fail` |
| `defects` | string[] | Linked defect identifiers; empty array only when `result` is `pass` and no defects were filed |
| `approved_exceptions` | string[] | Linked approved exception identifiers; empty array when none. An exception does not convert a missing cell into a pass |

### JSON Schema (Draft 2020-12)

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://lewo.local/schemas/browser/assistive-technology-execution-record.schema.json",
  "title": "Assistive-technology matrix execution record",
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
    "schema_version": { "type": "string", "const": "assistive-technology-execution/1" },
    "procedure_ref": {
      "type": "string",
      "const": "artifacts/browser/assistive-technology-procedure.md"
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
          "contains": { "$ref": "#/$defs/nvdaChromeWindowsCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/nvdaFirefoxWindowsCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/narratorEdgeWindowsCell" },
          "minContains": 1,
          "maxContains": 1
        },
        {
          "type": "array",
          "contains": { "$ref": "#/$defs/voiceoverSafariMacosCell" },
          "minContains": 1,
          "maxContains": 1
        }
      ]
    }
  },
  "$defs": {
    "flowResult": { "type": "string", "enum": ["pass", "fail"] },
    "observedVersion": {
      "type": "string",
      "minLength": 1,
      "pattern": "\\S",
      "not": {
        "enum": ["_unexecuted_", "generic", "placeholder"]
      }
    },
    "nvdaChromeWindowsCell": {
      "type": "object",
      "required": ["cell_id"],
      "properties": {
        "cell_id": { "const": "nvda-chrome-windows" }
      }
    },
    "nvdaFirefoxWindowsCell": {
      "type": "object",
      "required": ["cell_id"],
      "properties": {
        "cell_id": { "const": "nvda-firefox-windows" }
      }
    },
    "narratorEdgeWindowsCell": {
      "type": "object",
      "required": ["cell_id"],
      "properties": {
        "cell_id": { "const": "narrator-edge-windows" }
      }
    },
    "voiceoverSafariMacosCell": {
      "type": "object",
      "required": ["cell_id"],
      "properties": {
        "cell_id": { "const": "voiceover-safari-macos" }
      }
    },
    "cell": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "cell_id",
        "at_product",
        "at_name",
        "at_version",
        "browser_product",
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
        "cell_id": {
          "type": "string",
          "enum": [
            "nvda-chrome-windows",
            "nvda-firefox-windows",
            "narrator-edge-windows",
            "voiceover-safari-macos"
          ]
        },
        "at_product": {
          "type": "string",
          "enum": ["nvda", "narrator", "voiceover"]
        },
        "at_name": { "type": "string", "minLength": 1 },
        "at_version": { "$ref": "#/$defs/observedVersion" },
        "browser_product": {
          "type": "string",
          "enum": ["chrome", "firefox", "edge", "safari"]
        },
        "browser_name": { "type": "string", "minLength": 1 },
        "browser_version": { "$ref": "#/$defs/observedVersion" },
        "os_name": { "type": "string", "enum": ["Windows", "macOS"] },
        "os_version": { "$ref": "#/$defs/observedVersion" },
        "rc_image_digest": {
          "type": "string",
          "minLength": 7,
          "pattern": "^sha256:[0-9a-f]{64}$"
        },
        "fixture_version": { "$ref": "#/$defs/observedVersion" },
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
              "result": { "const": "fail" }
            },
            "required": ["result"]
          },
          "then": {
            "type": "object",
            "required": ["defects"],
            "properties": {
              "defects": {
                "type": "array",
                "minItems": 1,
                "items": { "type": "string", "minLength": 1 }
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
              "cell_id": { "const": "nvda-chrome-windows" }
            },
            "required": ["cell_id"]
          },
          "then": {
            "type": "object",
            "properties": {
              "at_product": { "const": "nvda" },
              "at_name": { "const": "NVDA" },
              "browser_product": { "const": "chrome" },
              "browser_name": { "const": "Google Chrome" },
              "os_name": { "const": "Windows" }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "cell_id": { "const": "nvda-firefox-windows" }
            },
            "required": ["cell_id"]
          },
          "then": {
            "type": "object",
            "properties": {
              "at_product": { "const": "nvda" },
              "at_name": { "const": "NVDA" },
              "browser_product": { "const": "firefox" },
              "browser_name": { "const": "Mozilla Firefox" },
              "os_name": { "const": "Windows" }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "cell_id": { "const": "narrator-edge-windows" }
            },
            "required": ["cell_id"]
          },
          "then": {
            "type": "object",
            "properties": {
              "at_product": { "const": "narrator" },
              "at_name": { "enum": ["Narrator", "Microsoft Narrator"] },
              "browser_product": { "const": "edge" },
              "browser_name": { "const": "Microsoft Edge" },
              "os_name": { "const": "Windows" }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "cell_id": { "const": "voiceover-safari-macos" }
            },
            "required": ["cell_id"]
          },
          "then": {
            "type": "object",
            "properties": {
              "at_product": { "const": "voiceover" },
              "at_name": { "enum": ["VoiceOver", "macOS VoiceOver"] },
              "browser_product": { "const": "safari" },
              "browser_name": { "enum": ["Safari", "Apple Safari"] },
              "os_name": { "const": "macOS" }
            }
          }
        }
      ]
    }
  }
}
```

The four `cells` entries MUST be the recorded pairings
`nvda-chrome-windows`, `nvda-firefox-windows`, `narrator-edge-windows`, and
`voiceover-safari-macos` with no duplicates. The schema
`contains`/`minContains`/`maxContains` constraints above reject missing or
duplicate `cell_id` values. Overall `result` is `pass` **if and only if**
`flows.guided`, `flows.compact`, and `flows.safe_fallback` are all `pass`.
Exact `at_name`, `at_version`, `browser_name`, `browser_version`, `os_name`,
`os_version`, and `fixture_version` are required; Playwright, WebKit, axe-core,
and other non-matrix products are not valid AT evidence. The schema
`observedVersion` definition requires at least one non-whitespace character and
rejects empty strings, whitespace-only strings, and the declared placeholders
`_unexecuted_`, `generic`, and `placeholder` on every AT, browser, OS, and
fixture version field. A cell with
`result` `fail` MUST include at least one linked `defects` identifier;
`defects` MAY be empty only when `result` is `pass`.

The external AT release operator MUST validate a filled record with the companion validator
`validateAssistiveTechnologyExecutionRecord` in
`web/assistive-technology-execution-record.ts` before treating it as evidence.
That validator compiles this schema and additionally requires every cell
`rc_image_digest` to equal the top-level `rc_image_digest` when both are
present, rejects Playwright / axe-core / WebKit product names, and rejects
empty, whitespace-only, case-insensitive, or whitespace-padded copies of the
declared version placeholders (`_unexecuted_`, `generic`, `placeholder`) on AT,
browser, OS, and fixture version fields. JSON Schema Draft 2020-12 cannot
express that parent/child digest equality or case-insensitive product/placeholder
bans without non-standard keywords. The schema `pattern` already rejects
whitespace-only observed versions; the companion still trims before the
placeholder comparison so padded copies cannot slip through.

### Markdown execution table (copy during external AT execution)

Fill only after the RC image exists. Values shown here are schema placeholders.

| cell_id | at_name | at_version | browser_name | browser_version | os_name | os_version | rc_image_digest | fixture_version | executed_on | guided | compact | safe_fallback | result | defects | approved_exceptions |
|---------|---------|------------|--------------|-----------------|---------|------------|-----------------|-----------------|-------------|--------|---------|---------------|--------|---------|---------------------|
| nvda-chrome-windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | Windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| nvda-firefox-windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | Windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| narrator-edge-windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | Windows | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |
| voiceover-safari-macos | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | macOS | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | _unexecuted_ | | |

## Non-claims

- This document does not record a browser/version, OS/version, AT/version, digest,
  fixture, date, or pass/fail from a real run.
- axe-core / Vitest (T239) and Playwright Chromium, Firefox, and WebKit results
  are not assistive-technology evidence.
- Playwright is not an AT execution route. This procedure does not provide an
  isolated Playwright AT config or `assistive-technology-rc.spec.ts`.
- Neighboring procedure files (`chrome-edge-procedure.md`, `firefox-procedure.md`,
  `safari-procedure.md`) and execution files
  (`assistive-technology-execution.md`, `browser-matrix-gate.md`) are not created
  by T245.
- T222/T240 host-local `guided_server` suites are not AT RC evidence.
