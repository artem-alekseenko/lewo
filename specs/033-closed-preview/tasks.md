---
description: "Task list for feature 033 closed preview"
---

# Tasks for Closed Preview

Sources: [spec.md](spec.md), [plan.md](plan.md). Commit messages use `(LEWO-033-Txxx)`. One task runs at a time. No task uses AI, a real
database, the test stand or `lewo.app`.

## Phase 1: User Story 2 – Documents are not needed while the site is closed (P1)

- [x] T001 [US2] Give the account policy a mode without documents, chosen when AccountPolicyRuntime is built in backend/crates/account_policy/src/interface/mod.rs and used by the evaluation in application/mod.rs, as FR-006 states. Both existing constructors keep requiring documents. Tests show that with an empty registry a verified email gives eligible with no document, that an unverified email and denied access do not, and that the same principal gets consent_required from a runtime that requires documents over the same stored revisions once a valid registry exists (FR-006, AC-US2-001, AC-US2-002) (depends: none) (validation: cargo-clippy; cargo-package-filter:account_policy:application; cargo-package-filter:account_policy:interface)

## Phase 2: User Story 1 – A closed site shows only the preview page (P1)

- [x] T002 [US1] Read LEWO_PREVIEW_LOGIN and LEWO_PREVIEW_PASSWORD_SHA256 in backend/crates/api_runtime/src/config/settings.rs into one optional setting with the rules of FR-001. Tests cover on, off, empty values, each refused form, and that neither the debug output nor an error contains a value (FR-001) (depends: none) (validation: cargo-clippy; cargo-package-filter:api_runtime:settings)
- [x] T003 [US1] Add backend/crates/api_runtime/src/http/preview_gate.rs with the preview page, its stylesheet, the form target and the cookie of FR-003 to FR-005, as a router and pure functions that issue and check the cookie. Tests cover a right and a wrong login and password, the eleventh attempt in a minute, a body that is too large, every attribute of the cookie, and a cookie that is changed, too old or made under another password (FR-003, FR-004, FR-005) (depends: T002) (validation: cargo-clippy; cargo-package-filter:api_runtime:preview_gate)
- [x] T004 [US1] Add to backend/crates/api_runtime/src/http/preview_gate.rs the layer that applies FR-002 to a router, and put it around the whole router in composition/guided_application.rs and composition/application.rs when the setting is present; the same setting selects the policy mode of T001. Tests of the layer cover a page, an asset, sw.js, an API path and the open paths with and without a valid cookie, and tests of the composition show that without the setting nothing changes (FR-002, FR-006) (depends: T001, T003) (validation: cargo-clippy; cargo-package-filter:api_runtime:preview_gate; cargo-package-filter:api_runtime:guided_application; cargo-package-filter:api_runtime:application; cargo-test:runtime_building_blocks)

## Phase 3: User Story 3 – The site cannot open by accident without documents (P1)

- [ ] T005 [US3] Let account_policy answer whether the document registry is valid now, and let the start of the application in backend/crates/api_runtime/src/composition ask it once before it listens when the Firebase project is lewo-prod and the preview is off. An invalid registry stops the start with an error that names the missing approved documents and the two settings. Tests cover an invalid and a valid registry, the preview on, and another project (FR-007, AC-US3-001) (depends: T004) (validation: cargo-clippy; cargo-package-filter:account_policy:interface; cargo-package-filter:api_runtime:composition)

## Phase 4: Delivery and present rules

- [ ] T006 Pass the two settings to the service app in deploy/compose.yaml and deploy/isolated-test/compose.yaml, empty by default, and let deploy/isolated-test/ansible/roles/lewo_isolated_test/files/compose-step.sh read them from secrets/preview.env with the same strictness as vocabulary.env. deploy/isolated-test/ansible/tests/test_isolated_release.sh gets cases for a missing, a valid and an invalid file; the executor runs it and states the result in its report (FR-008) (depends: T002) (validation: cargo-fmt-check)
- [ ] T007 Add deploy/ansible/closed-preview-runbook.md in plain Russian: create a random password of at least 128 bits and its hash, where the values go on test.lewo.app and on lewo.app, change the password, and open the site after approved documents are published. It contains no real value (FR-008) (depends: T005, T006) (validation: cargo-fmt-check)
- [ ] T008 State the new behaviour in docs/specification: POL-001, POL-009, POL-012 and POL-013 for the mode without documents in account-policy.md, and new rules with the next free numbers for the preview page, its cookie and the refused start in delivery-and-operation.md. The item Published legal documents under Not built in README.md says that they are needed before the preview is switched off (FR-009) (depends: T004, T005) (validation: cargo-fmt-check)
