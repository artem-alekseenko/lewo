# Chrome and Edge latest-two-major execution record

**Feature**: `001-language-profile-onboarding`
**Task**: T320
**Procedure**: `artifacts/browser/chrome-edge-procedure.md`
**Date**: 2026-10-06
**Status**: Executed against the T297 RC image digest. All four cells **fail** because `flows.compact` and `flows.safe_fallback` failed. This file is execution evidence, not a T328 pass.

T320 launched real Chrome and Edge binaries through `web/playwright.chrome-edge.rc.config.ts` and `tests/browser-matrix/chrome-edge-rc.spec.ts` against `LEWO_RC_ORIGIN=http://127.0.0.1:8080` (production Vue plus `api_runtime` from the T297 digest, not Vite `:5173` and not host-local `guided_server`). Current-stable cells used `LEWO_CHROME_CURRENT_MAJOR_EXECUTABLE` / `LEWO_EDGE_CURRENT_MAJOR_EXECUTABLE` because Playwright `channel` lookup requires `/opt/google/chrome` and `/opt/microsoft/msedge`, which this host cannot install. Previous-stable cells used the required `LEWO_*_PREVIOUS_MAJOR_EXECUTABLE` paths.

## Identified Stable majors (executed_on 2026-10-06)

| Product | Slot | Binary `--version` |
|---------|------|--------------------|
| Google Chrome | current-stable | Google Chrome 154.0.8037.97 |
| Google Chrome for Testing | previous-stable | Google Chrome for Testing 153.0.8010.52 |
| Microsoft Edge | current-stable | Microsoft Edge 154.0.4258.62 |
| Microsoft Edge | previous-stable | Microsoft Edge 153.0.4234.48 |

OS: Linux, Ubuntu 24.04.5 LTS (WSL2), kernel 6.18.40.1-microsoft-standard-WSL2.

## Build / image digest

- T297 file `artifacts/security/image-digest.txt`: `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`
- Running app container `lewo-language-profile-onboarding-app-1` image: `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3` (`lewo-language-profile-onboarding:local` / `:t297-rc`)

Every cell `rc_image_digest` equals that T297 digest.

## Fixture version

`language-catalogue/v1` (`backend/bootstrap/language-catalogue/v1.json`) plus four bounded synthetic k6 identity principals provisioned into the running RC `identity_access` schema (Firebase test users; tokens not recorded here). Compact principal: confirmed adult eligibility and sticky compact assignment on experiment `language-profile-onboarding-layout` v1 (status `active`). Guided, safe-fallback, and localization principals remain `adult_experiment_eligibility=unknown` (`guided_without_assignment`).

## Per-flow outcomes (same required-flow result on all four cells)

| Flow | Result | Evidence |
|------|--------|----------|
| guided | pass | Keyboard Arabic guided completion persisted via same-origin `GET /api/v1/language-profile` on every cell. |
| compact | fail | Compact resolve returned HTTP 200. Production client entered `compatibility_fallback` (`data-phase=compatibility_fallback`). Assigned compact `experimentDelivery.experimentVersion` is a JSON integer; web `parseScreenDocument` / `readAssignedExperiment` require a string (`T320-DEF-COMPACT-INVALID-DOCUMENT`). |
| safe_fallback | fail | Resolve returned HTTP 200, not 406. Production Vue reports compact-capable ClientCapabilities, so the RC `api_runtime` issues a ScreenDocument. Playwright does not `route.fulfill` ScreenDocument (`T320-DEF-SAFE-FALLBACK-NO-406`). |
| script/region (AC-US5-004, not a `flows` key) | pass | Guided localization principal saved zh-Hans / zh-Hant / pt-BR through the RC stack on every cell. Chrome current-stable first attempt returned HTTP 503 on resolve; the same spec passed on an immediate retry (1.5s). |

`result` is `fail` because `flows.compact` and `flows.safe_fallback` are `fail`. No approved exceptions.

## Filled record

```json
{
  "schema_version": "chrome-edge-execution/1",
  "procedure_ref": "artifacts/browser/chrome-edge-procedure.md",
  "rc_image_digest": "sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3",
  "executed_on": "2026-10-06",
  "cells": [
    {
      "product": "chrome",
      "major_slot": "current-stable",
      "browser_name": "Google Chrome",
      "browser_version": "154.0.8037.97",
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
      "product": "chrome",
      "major_slot": "previous-stable",
      "browser_name": "Google Chrome for Testing",
      "browser_version": "153.0.8010.52",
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
      "product": "edge",
      "major_slot": "current-stable",
      "browser_name": "Microsoft Edge",
      "browser_version": "154.0.4258.62",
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
      "product": "edge",
      "major_slot": "previous-stable",
      "browser_name": "Microsoft Edge",
      "browser_version": "153.0.4234.48",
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
| chrome | current-stable | Google Chrome | 154.0.8037.97 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |
| chrome | previous-stable | Google Chrome for Testing | 153.0.8010.52 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |
| edge | current-stable | Microsoft Edge | 154.0.4258.62 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |
| edge | previous-stable | Microsoft Edge | 153.0.4234.48 | Linux | Ubuntu 24.04.5 LTS (WSL2) | sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3 | language-catalogue/v1 | 2026-10-06 | pass | fail | fail | fail | T320-DEF-COMPACT-INVALID-DOCUMENT; T320-DEF-SAFE-FALLBACK-NO-406 | |

## Linked defects

| Id | Summary |
|----|---------|
| T320-DEF-COMPACT-INVALID-DOCUMENT | Assigned compact `experimentDelivery.experimentVersion` is a JSON integer (`LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION: i32` on `ExperimentDeliveryBody::Assigned`). Contract `ExperimentVersion.json` and web `parseScreenDocument` / `readAssignedExperiment` require a string. The production Vue in the T297 image enters `compatibility_fallback` after HTTP 200. Not a T320 product fix: rebuilding the RC image would change the digest under test. |
| T320-DEF-SAFE-FALLBACK-NO-406 | Safe-fallback principal resolve returned HTTP 200. Production Chrome/Edge advertise compact-capable ClientCapabilities; RC `api_runtime` therefore does not emit `screen_compatibility_unavailable`. Playwright does not `route.fulfill` ScreenDocument (T242 procedure). |

Tokens, Firebase API keys, and service-account material are omitted (RV-SEC-003).
