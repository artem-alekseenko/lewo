# Firefox latest-two-major execution record

**Feature**: `001-language-profile-onboarding`
**Task**: T321
**Procedure**: `artifacts/browser/firefox-procedure.md`
**Date**: 2026-10-06
**Status**: Executed against the T297 RC image digest. Both cells **fail** because `flows.compact` and `flows.safe_fallback` failed. This file is execution evidence, not a T328 pass.

T321 launched real Mozilla Firefox binaries through `web/playwright.firefox.rc.config.ts` (`createFirefoxRcPlaywrightConfig`) and `tests/browser-matrix/firefox-rc.spec.ts` against `LEWO_RC_ORIGIN=http://127.0.0.1:8080` (production Vue plus `api_runtime` from the T297 digest, not Vite `:5173` and not host-local `guided_server`). Both cells set `use.launchOptions.executablePath` to the identified Stable binary and `use.channel = "moz-firefox"` (WebDriver BiDi protocol selector). Playwright 1.61's default Firefox launcher injects `-juggler-pipe`, which stock Mozilla Firefox does not speak; `moz-firefox` selects BiDi while `executablePath` still binds the Rapid Release binary. That channel is defined by the isolated factory, is not a T241 supporting-automation project, and is not an `npx playwright test` CLI flag. Playwright bundled Firefox was not used. Native user agent was not overridden.

## Identified Stable majors (executed_on 2026-10-06)

Mozilla product-details `LATEST_FIREFOX_VERSION` was `157.0.1` (Rapid Release Stable). Previous Rapid Release Stable major was `156.0.1`. Binaries were Mozilla Firefox tarballs from `ftp.mozilla.org`, not ESR / Beta / Developer Edition / Nightly / Playwright-packaged Firefox.

| Product | Slot | Binary `--version` |
|---------|------|--------------------|
| Mozilla Firefox | current-stable | Mozilla Firefox 157.0.1 |
| Mozilla Firefox | previous-stable | Mozilla Firefox 156.0.1 |

OS: Linux, Ubuntu 24.04.5 LTS (WSL2), kernel 6.18.40.1-microsoft-standard-WSL2.

## Build / image digest

- T297 file `artifacts/security/image-digest.txt`: `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`
- Running app container `lewo-language-profile-onboarding-app-1` image: `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3` (`lewo-language-profile-onboarding:t297-rc`)

Every cell `rc_image_digest` equals that T297 digest.

## Fixture version

`language-catalogue/v1` (`backend/bootstrap/language-catalogue/v1.json`) plus four bounded synthetic k6 identity principals provisioned into the running RC `identity_access` schema (Firebase test users; tokens not recorded here). Compact principal: confirmed adult eligibility and sticky compact assignment on experiment `language-profile-onboarding-layout` v1 (status `active`). Guided, safe-fallback, and localization principals remain `adult_experiment_eligibility=unknown` (`guided_without_assignment`).

## Per-flow outcomes (same required-flow result on both cells)

| Flow | Result | Evidence |
|------|--------|----------|
| guided | pass | Keyboard Arabic guided completion persisted via same-origin `GET /api/v1/language-profile` (`version` 1; native/learning/target catalogue options `ar`/`he`/`en`) on every cell. Correction rerun of both cells passed guided on the first attempt. |
| compact | fail | Compact resolve returned HTTP 200. Production client entered `compatibility_fallback` (`data-phase=compatibility_fallback`). Assigned compact `experimentDelivery.experimentVersion` is a JSON integer; web `parseScreenDocument` / `readAssignedExperiment` require a string (`T320-DEF-COMPACT-INVALID-DOCUMENT`). |
| safe_fallback | fail | Resolve returned HTTP 200, not 406. Production Firefox reports compact-capable ClientCapabilities, so the RC `api_runtime` issues a ScreenDocument. Playwright does not `route.fulfill` ScreenDocument (`T320-DEF-SAFE-FALLBACK-NO-406`). |
| script/region (AC-US5-004, not a `flows` key) | pass | Guided localization principal saved zh-Hans / zh-Hant / pt-BR through the RC stack on every cell. |

`result` is `fail` because `flows.compact` and `flows.safe_fallback` are `fail`. No approved exceptions.

Companion validator `validateFirefoxExecutionRecord` in `web/firefox-execution-record.ts` accepted the filled record below.

Correction rerun (same date, after F001 GET native/learning/target asserts and F004 factory-owned `moz-firefox` channel): both procedure cell invocations again recorded `guided`/`localization` pass and `compact`/`safe_fallback` fail. Playwright exit code was 1 on each cell because two required flows failed; that is execution evidence, not a T328 pass.

F001/F002 durable-evidence correction (same date): both Rapid Release cells were re-executed against the same T297 digest after a fixture reset of prior T321 language-profile and onboarding-session rows (compact sticky assignment kept). Current-stable Mozilla Firefox 157.0.1: Playwright exit 1, 2 passed / 2 failed. Previous-stable Mozilla Firefox 156.0.1: Playwright exit 1, 2 passed / 2 failed. Per-flow results unchanged. Targeted Vitest, `generate-language-profile-onboarding-tasks.py --check`, and `verify-language-profile-onboarding-tasks.py` were re-run in the same session.

## Filled record

```json
{
  "schema_version": "firefox-execution/1",
  "procedure_ref": "artifacts/browser/firefox-procedure.md",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "executed_on": "2026-10-06",
  "cells": [
    {
      "product": "firefox",
      "major_slot": "current-stable",
      "browser_name": "Mozilla Firefox",
      "browser_version": "157.0.1",
      "os_name": "Linux",
      "os_version": "Ubuntu 24.04.5 LTS (WSL2)",
      "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
      "fixture_version": "language-catalogue/v1",
      "executed_on": "2026-10-06",
      "result": "fail",
      "flows": {
        "guided": "pass",
        "compact": "fail",
        "safe_fallback": "fail"
      },
      "defects": [
        "T320-DEF-COMPACT-INVALID-DOCUMENT",
        "T320-DEF-SAFE-FALLBACK-NO-406"
      ],
      "approved_exceptions": []
    },
    {
      "product": "firefox",
      "major_slot": "previous-stable",
      "browser_name": "Mozilla Firefox",
      "browser_version": "156.0.1",
      "os_name": "Linux",
      "os_version": "Ubuntu 24.04.5 LTS (WSL2)",
      "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
      "fixture_version": "language-catalogue/v1",
      "executed_on": "2026-10-06",
      "result": "fail",
      "flows": {
        "guided": "pass",
        "compact": "fail",
        "safe_fallback": "fail"
      },
      "defects": [
        "T320-DEF-COMPACT-INVALID-DOCUMENT",
        "T320-DEF-SAFE-FALLBACK-NO-406"
      ],
      "approved_exceptions": []
    }
  ]
}
```

## Markdown execution table

| product | major_slot | browser_name | browser_version | os_name | os_version | rc_image_digest | fixture_version | executed_on | guided | compact | safe_fallback | result | defects | approved_exceptions |
|---------|------------|--------------|-----------------|---------|------------|-----------------|-----------------|-------------|--------|---------|---------------|--------|---------|---------------------|
| firefox | current-stable | Mozilla Firefox | 157.0.1 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |
| firefox | previous-stable | Mozilla Firefox | 156.0.1 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |

## Linked defects

| Id | Summary |
|----|---------|
| T320-DEF-COMPACT-INVALID-DOCUMENT | Assigned compact `experimentDelivery.experimentVersion` is a JSON integer (`LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION: i32` on `ExperimentDeliveryBody::Assigned`). Contract `ExperimentVersion.json` and web `parseScreenDocument` / `readAssignedExperiment` require a string. The production Vue in the T297 image enters `compatibility_fallback` after HTTP 200. Observed on both Firefox cells. Not a T321 product fix: rebuilding the RC image would change the digest under test. |
| T320-DEF-SAFE-FALLBACK-NO-406 | Safe-fallback principal resolve returned HTTP 200. Production Firefox advertises compact-capable ClientCapabilities; RC `api_runtime` therefore does not emit `screen_compatibility_unavailable`. Playwright does not `route.fulfill` ScreenDocument (T243 procedure). Observed on both Firefox cells. |

Tokens, Firebase API keys, and service-account material are omitted (RV-SEC-003).

## Cell invocations (F001 durable-evidence correction rerun)

From `web/`, with `LEWO_RC_ORIGIN=http://127.0.0.1:8080` and `LEWO_RC_WEBSERVER_COMMAND=true`. Synthetic bearers were sourced from the host session file and are not recorded. Each cell used `--reporter=line` so pass/fail lines are in the captured stdout.

Cell `firefox` × `current-stable` (Mozilla Firefox 157.0.1):

```bash
LEWO_FIREFOX_CELL=firefox-current-stable \
  LEWO_FIREFOX_CURRENT_MAJOR_EXECUTABLE=$HOME/.local/share/lewo-t321-browsers/current/firefox/firefox \
  npx playwright test --config=playwright.firefox.rc.config.ts \
  --project=firefox-current-stable \
  tests/browser-matrix/firefox-rc.spec.ts
```

Exit 1. Guided and localization passed (including same-origin GET native/learning/target option IDs). Compact and safe-fallback failed (`T320-DEF-COMPACT-INVALID-DOCUMENT`, `T320-DEF-SAFE-FALLBACK-NO-406`).

Cell `firefox` × `previous-stable` (Mozilla Firefox 156.0.1):

```bash
LEWO_FIREFOX_CELL=firefox-previous-stable \
  LEWO_FIREFOX_PREVIOUS_MAJOR_EXECUTABLE=$HOME/.local/share/lewo-t321-browsers/previous/firefox/firefox \
  npx playwright test --config=playwright.firefox.rc.config.ts \
  --project=firefox-previous-stable \
  tests/browser-matrix/firefox-rc.spec.ts
```

Exit 1 with the same per-flow results as current-stable.
