# Real-Safari external execution handoff

**Feature**: `001-language-profile-onboarding`
**Task**: T322
**Date**: 2026-10-06
**Status**: **`pending` — production Safari gate `closed`**

This file is the T322 operator handoff for FR-A11Y-011 / CL-002 latest-two-stable
Safari.app cells. It binds those cells to the T297 RC digest, the T244 procedure,
the execution-record schema, and the required operator inputs. It is **not**
Safari execution evidence, **not** a browser-matrix pass, and **not** an open
production gate.

The autonomous campaign **MUST NOT** execute or synthesize Safari evidence. This
host is not real macOS and does not expose Safari.app. Playwright WebKit
(`web/playwright.config.ts` project `webkit`, including
`devices["Desktop Safari"]`) is supporting automation only (T241, research.md
§14) and **MUST NOT** be treated as a substitute for Safari.app.

T328 MUST NOT accept this handoff, `artifacts/browser/safari-procedure.md`,
unfilled `_unexecuted_` templates, or Playwright WebKit results as passing
Safari evidence.

## Gate status

| Field | Value |
|-------|--------|
| Handoff status | `pending` |
| Production Safari gate | `closed` |
| Genuine `artifacts/browser/safari-execution.md` | **absent** (not created by T322) |
| Allowed close condition | External operator fills both required Safari.app cells on real macOS or an approved provider that exposes Safari.app, against the bound T297 digest, and `validateSafariExecutionRecord` accepts the record |

Status remains `pending` and the gate remains `closed` until that close
condition is met. A later filled execution record may change evidence state;
this handoff itself is not a pass.

```json
{
  "schema_version": "safari-manual-gate/1",
  "task": "T322",
  "handoff_status": "pending",
  "production_gate": "closed",
  "procedure_ref": "artifacts/browser/safari-procedure.md",
  "execution_record_ref": "artifacts/browser/safari-execution.md",
  "validator": "web/safari-execution-record.ts#validateSafariExecutionRecord",
  "rc_image_digest_ref": "artifacts/security/image-digest.txt",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "webkit_substitute": false,
  "autonomous_execution": false,
  "required_cells": [
    {
      "product": "safari",
      "major_slot": "current-stable",
      "host_kind": "macos | approved-provider",
      "browser_name": "Safari | Apple Safari",
      "os_name": "macOS",
      "status": "pending"
    },
    {
      "product": "safari",
      "major_slot": "previous-stable",
      "host_kind": "macos | approved-provider",
      "browser_name": "Safari | Apple Safari",
      "os_name": "macOS",
      "status": "pending"
    }
  ]
}
```

## Bound RC digest (T297)

| Source | Digest |
|--------|--------|
| `artifacts/security/image-digest.txt` | `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3` |

Every future Safari execution-record `rc_image_digest` (top-level and per cell)
MUST equal that T297 value. The operator MUST serve the production Vue build and
`api_runtime` from that image. Host-local T222
`cargo run -p api_runtime --bin guided_server` is **not** the RC stack and MUST
NOT be used for these cells.

## Bound procedure and execution-record schema (T244)

| Binding | Path / identity |
|---------|-----------------|
| Procedure | `artifacts/browser/safari-procedure.md` |
| Destination execution record | `artifacts/browser/safari-execution.md` (external operator writes this; T322 does not) |
| Schema id | `https://lewo.local/schemas/browser/safari-execution-record.schema.json` |
| `schema_version` | `safari-execution/1` |
| `procedure_ref` | `artifacts/browser/safari-procedure.md` |
| Companion validator | `validateSafariExecutionRecord` in `web/safari-execution-record.ts` |

The operator MUST copy the procedure's result schema into
`artifacts/browser/safari-execution.md`, fill one object per required cell, and
validate with `validateSafariExecutionRecord` before treating the file as
evidence. Procedure templates with empty or `_unexecuted_` values are not
evidence.

## Required latest-two-stable Safari.app cells

Safari majors are identified **on the external execution date**, not on this
handoff date. Do not invent versions here.

| product | major_slot | Meaning | Cell status |
|---------|------------|---------|-------------|
| safari | current-stable | Highest shipping **stable** Safari.app major at execution date, on real macOS or an approved provider that exposes Safari.app | `pending` |
| safari | previous-stable | Immediately prior **stable** Safari.app major on a distinct Safari.app binary (often a second macOS version or provider session) | `pending` |

Safari Technology Preview, beta, iOS/iPadOS Safari, Playwright bundled WebKit,
`devices["Desktop Safari"]`, Chromium, Chrome, Edge, and Firefox are not slots.

Each cell remains incomplete until every required execution-record field is
filled with values **observed at execution time**:

`product`, `major_slot`, `host_kind`, `provider_name`, `browser_name`,
`browser_version`, `os_name`, `os_version`, `rc_image_digest`,
`fixture_version`, `executed_on`, `result`, `flows.guided`, `flows.compact`,
`flows.safe_fallback`, `defects`, `approved_exceptions`.

`host_kind` MUST be `macos` or `approved-provider`. When `macos`,
`provider_name` MUST be `local-macos`. `browser_name` MUST be `Safari` or
`Apple Safari`. `os_name` MUST be `macOS`. `result` may be `pass` only when
every required flow passed.

## Required operator inputs

The external Safari release operator MUST supply these inputs. Do not commit
tokens, provider credentials, or secrets.

| Input | Rule |
|-------|------|
| Current-stable Safari.app session | Real macOS or approved provider exposing Safari.app for the current-stable major identified that day |
| Previous-stable Safari.app session | Distinct Safari.app binary for the previous-stable major; do not reuse the current-stable binary |
| `LEWO_RC_ORIGIN` | Same-origin URL of the T297 RC stack (production Vue + `api_runtime`). Not Vite `:5173`, not T222 `guided_server` |
| `LEWO_RC_WEBSERVER_COMMAND` | Starts or reuses that RC stack from the bound digest; MAY be `true` if already listening |
| `LEWO_SAFARI_HOST_KIND` | `macos` or `approved-provider` |
| `LEWO_SAFARI_PROVIDER_NAME` | `local-macos` when host kind is `macos`; otherwise the approved provider product name. MUST NOT name WebKit or Playwright |
| `LEWO_RC_SYNTHETIC_TOKEN_GUIDED` | Bounded synthetic guided bearer loaded into the RC stack. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_COMPACT` | Bounded synthetic compact bearer. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_SAFE_FALLBACK` | Bounded synthetic safe-fallback bearer. Do not record the token |
| `LEWO_RC_SYNTHETIC_TOKEN_LOCALIZATION` | Bounded synthetic localization bearer. Do not record the token |
| Keyboard flows | Guided, compact, and safe-fallback sequences from `artifacts/browser/safari-procedure.md` in Safari.app (T222 online journeys are supporting automation only and MUST NOT replace these cells) |
| Filled execution record | `artifacts/browser/safari-execution.md` validated by `validateSafariExecutionRecord` |

Auth in Safari.app uses the test-only composition hook
`__LEWO_EXPLICIT_AUTH_COMPOSITION__` (`kind: "test"`). Do not pass tokens via
Vite mode, public env, query parameters, or storage. Do not use production
Firebase.

## Autonomous campaign non-execution

T322 did **not**:

- open Safari.app, Safari Technology Preview, or any macOS UI;
- identify or record Safari major versions;
- fill `browser_version`, `os_version`, `executed_on`, `result`, or `flows`;
- create `artifacts/browser/safari-execution.md`;
- run `npx playwright test`, `--browser webkit`, or a Playwright websocket
  attach as Safari evidence;
- treat T241 WebKit, T222 `guided_server` e2e, or T320/T321 Chromium/Firefox
  records as Safari cells.

Those omissions are required. They are not a pass.

## Non-claims

- Playwright WebKit is supporting only (research.md §14). It is not Safari.
- This handoff is not passing acceptance evidence (T324 lists it as an
  unresolved external rollout gate; T328 keeps the browser matrix closed until
  a genuine validator-accepted Safari record exists).
- Neighboring T323 assistive-technology handoff is out of scope here.
