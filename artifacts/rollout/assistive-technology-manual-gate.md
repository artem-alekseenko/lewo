# Assistive-technology external execution handoff

**Feature**: `001-language-profile-onboarding`
**Task**: T323
**Date**: 2026-10-06
**Status**: **`pending` — production assistive-technology gate `closed`**

This file is the T323 operator handoff for FR-A11Y-002, FR-A11Y-003,
FR-A11Y-004, FR-A11Y-005, AC-US5-002, and `quickstart.md` §9 recorded
Windows/macOS screen-reader cells.
It binds those cells to the T297 RC digest, the T245 procedure, the
execution-record schema, and the required human-operator inputs. It is **not**
assistive-technology execution evidence, **not** a browser-matrix pass, and
**not** an open production gate.

The autonomous campaign **MUST NOT** execute or synthesize AT evidence. This
host does not provide an interactive NVDA, Narrator, or VoiceOver session on
the recorded real browsers. Automated axe-core / Vitest checks (T239,
`npm run test:a11y --prefix web`) and Playwright Chromium, Firefox, and WebKit
projects (T241, including `devices["Desktop Safari"]`) are supporting
automation only and **MUST NOT** be treated as a substitute for the four
recorded screen-reader cells.

T328 MUST NOT accept this handoff, `artifacts/browser/assistive-technology-procedure.md`,
unfilled `_unexecuted_` templates, T239 axe-core output, or Playwright results
as passing assistive-technology evidence.

## Gate status

| Field | Value |
|-------|--------|
| Handoff status | `pending` |
| Production assistive-technology gate | `closed` |
| Genuine `artifacts/browser/assistive-technology-execution.md` | **absent** (not created by T323) |
| Allowed close condition | External human operator fills all four required Windows/macOS screen-reader cells with genuine interactive AT evidence against the bound T297 digest, and `validateAssistiveTechnologyExecutionRecord` accepts the record |

Status remains `pending` and the gate remains `closed` until that close
condition is met. A later filled execution record may change evidence state;
this handoff itself is not a pass.

```json
{
  "schema_version": "assistive-technology-manual-gate/1",
  "task": "T323",
  "handoff_status": "pending",
  "production_gate": "closed",
  "procedure_ref": "artifacts/browser/assistive-technology-procedure.md",
  "execution_record_ref": "artifacts/browser/assistive-technology-execution.md",
  "validator": "web/assistive-technology-execution-record.ts#validateAssistiveTechnologyExecutionRecord",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "playwright_substitute": false,
  "axe_core_substitute": false,
  "autonomous_execution": false,
  "required_cells": [
    {
      "cell_id": "nvda-chrome-windows",
      "at_product": "nvda",
      "at_name": "NVDA",
      "browser_product": "chrome",
      "browser_name": "Google Chrome",
      "os_name": "Windows",
      "host_kind": "windows | approved-provider",
      "status": "pending"
    },
    {
      "cell_id": "nvda-firefox-windows",
      "at_product": "nvda",
      "at_name": "NVDA",
      "browser_product": "firefox",
      "browser_name": "Mozilla Firefox",
      "os_name": "Windows",
      "host_kind": "windows | approved-provider",
      "status": "pending"
    },
    {
      "cell_id": "narrator-edge-windows",
      "at_product": "narrator",
      "at_name": "Narrator | Microsoft Narrator",
      "browser_product": "edge",
      "browser_name": "Microsoft Edge",
      "os_name": "Windows",
      "host_kind": "windows | approved-provider",
      "status": "pending"
    },
    {
      "cell_id": "voiceover-safari-macos",
      "at_product": "voiceover",
      "at_name": "VoiceOver | macOS VoiceOver",
      "browser_product": "safari",
      "browser_name": "Safari | Apple Safari",
      "os_name": "macOS",
      "host_kind": "macos | approved-provider",
      "status": "pending"
    }
  ]
}
```

## Bound RC digest (T297)

| Source | Digest |
|--------|--------|
| `artifacts/security/image-digest.txt` | `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3` |

Every future assistive-technology execution-record `rc_image_digest` (top-level
and per cell) MUST equal that T297 value. The operator MUST serve the
production Vue build and `api_runtime` from that image. Host-local T222
`cargo run -p api_runtime --bin guided_server` is **not** the RC stack and MUST
NOT be used for these cells.

## Bound procedure and execution-record schema (T245)

| Binding | Path / identity |
|---------|-----------------|
| Procedure | `artifacts/browser/assistive-technology-procedure.md` |
| Destination execution record | `artifacts/browser/assistive-technology-execution.md` (external human operator writes this; T323 does not) |
| Schema id | `https://lewo.local/schemas/browser/assistive-technology-execution-record.schema.json` |
| `schema_version` | `assistive-technology-execution/1` |
| `procedure_ref` | `artifacts/browser/assistive-technology-procedure.md` |
| Companion validator | `validateAssistiveTechnologyExecutionRecord` in `web/assistive-technology-execution-record.ts` |

The operator MUST copy the procedure's result schema into
`artifacts/browser/assistive-technology-execution.md`, fill one object per
required cell, and validate with `validateAssistiveTechnologyExecutionRecord`
before treating the file as evidence. Procedure templates with empty or
`_unexecuted_` values are not evidence.

## Required Windows/macOS screen-reader cells

AT, browser, and OS versions are identified **on the external execution date**,
not on this handoff date. Do not invent versions here. Pairings are fixed; do
not swap AT, browser, or OS across cells.

| cell_id | AT | Browser | OS | Host | Cell status |
|---------|----|---------|----|------|-------------|
| nvda-chrome-windows | NVDA | Google Chrome | Windows | Real Windows or an approved provider that exposes NVDA and Google Chrome | `pending` |
| nvda-firefox-windows | NVDA | Mozilla Firefox | Windows | Real Windows or an approved provider that exposes NVDA and Mozilla Firefox | `pending` |
| narrator-edge-windows | Narrator or Microsoft Narrator | Microsoft Edge | Windows | Real Windows or an approved provider that exposes Narrator and Microsoft Edge | `pending` |
| voiceover-safari-macos | VoiceOver or macOS VoiceOver | Safari.app | macOS | Real macOS or an approved provider that exposes VoiceOver and Safari.app | `pending` |

JAWS, TalkBack, iOS VoiceOver, Orca, ChromeVox, and other ATs are not slots.
Beta, Dev, Canary, ESR, Safari Technology Preview, Playwright-packaged
browsers, WebKit-in-Playwright, Chromium, and axe-core are not slots.

Each cell remains incomplete until every required execution-record field is
filled with values **observed at execution time**:

`cell_id`, `at_product`, `at_name`, `at_version`, `browser_product`,
`browser_name`, `browser_version`, `os_name`, `os_version`, `rc_image_digest`,
`fixture_version`, `executed_on`, `result`, `flows.guided`, `flows.compact`,
`flows.safe_fallback`, `defects`, `approved_exceptions`.

`os_name` MUST be `Windows` for the three Windows cells and `macOS` for
`voiceover-safari-macos`. `result` may be `pass` only when every required flow
passed. There is no Playwright Path A for this evidence.

## Required human-operator inputs

The external AT release operator MUST supply these inputs. Do not commit
tokens, provider credentials, or secrets.

| Input | Rule |
|-------|------|
| NVDA + Google Chrome on Windows | Real Windows or approved provider exposing NVDA and Google Chrome for `nvda-chrome-windows` |
| NVDA + Mozilla Firefox on Windows | Real Windows or approved provider exposing NVDA and Mozilla Firefox for `nvda-firefox-windows` |
| Narrator + Microsoft Edge on Windows | Real Windows or approved provider exposing Narrator and Microsoft Edge for `narrator-edge-windows` |
| VoiceOver + Safari.app on macOS | Real macOS or approved provider exposing VoiceOver and Safari.app for `voiceover-safari-macos`; not iOS/iPadOS VoiceOver, not Safari Technology Preview, not Playwright WebKit |
| Exact AT / browser / OS versions | Recorded from each product About / Settings surface on the execution date; family names without a version are incomplete |
| `LEWO_RC_ORIGIN` | Same-origin URL of the T297 RC stack (production Vue + `api_runtime`). Not Vite `:5173`, not T222 `guided_server` |
| `LEWO_RC_WEBSERVER_COMMAND` | Starts or reuses that RC stack from the bound digest; MAY be `true` if already listening |
| `LEWO_RC_SYNTHETIC_TOKEN_GUIDED` | Bounded synthetic guided bearer loaded into the RC stack. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_COMPACT` | Bounded synthetic compact bearer. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | Bounded synthetic safe-fallback bearer. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION` | Bounded synthetic localization bearer. Do not record the token |
| Interactive AT flows | Guided, compact, and safe-fallback sequences from `artifacts/browser/assistive-technology-procedure.md` using the named AT (keyboard / AT commands; no pointer-only path). T222 online journeys and T239 axe-core checks are supporting automation only and MUST NOT replace these cells |
| Filled execution record | `artifacts/browser/assistive-technology-execution.md` validated by `validateAssistiveTechnologyExecutionRecord` |

Auth in the real browser uses the test-only composition hook
`__LEWO_EXPLICIT_AUTH_COMPOSITION__` (`kind: "test"`). Do not pass tokens via
Vite mode, public env, query parameters, or storage. Do not use production
Firebase. The operator MAY use a document-start init equivalent of Playwright
`addInitScript` to inject the composition; that init is not itself AT evidence.

## Autonomous campaign non-execution

T323 did **not**:

- start NVDA, Narrator, VoiceOver, or any other screen reader;
- open Google Chrome, Mozilla Firefox, Microsoft Edge, or Safari.app as an AT
  session;
- identify or record AT, browser, or OS versions;
- fill `at_version`, `browser_version`, `os_version`, `executed_on`, `result`,
  or `flows`;
- create `artifacts/browser/assistive-technology-execution.md`;
- run `npx playwright test`, `npm run test:a11y --prefix web`, or
  `npm run test:e2e:browser-matrix --prefix web` as AT evidence;
- treat T239 axe-core / Vitest, T241 Playwright, T222 `guided_server` e2e, or
  T320/T321/T322 browser cells as screen-reader cells.

Those omissions are required. They are not a pass.

## Non-claims

- axe-core / Vitest (T239) and Playwright Chromium, Firefox, and WebKit
  (T241) are supporting only (`quickstart.md` §9). They are not the recorded
  screen-reader matrix.
- This handoff is not passing acceptance evidence (T324 lists it as an
  unresolved external rollout gate; T328 keeps the browser matrix closed until
  a genuine validator-accepted AT record exists).
- Neighboring T322 Safari.app keyboard handoff is out of scope here. Safari
  latest-two-stable cells do not record AT names.
