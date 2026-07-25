## Phase 4: TypeSpec Consumer and Generated-Contract Validation

**Purpose**: Executable regeneration and fixture validation; never edit generated artifacts.

**Prerequisites**: Committed TypeSpec source, contract package lockfile, and
generated baseline under
`specs/001-language-profile-onboarding/contracts/` are planning artifacts and
are not created by Phase 1 tasks. Generated artifacts remain derived from
TypeSpec and must not be edited manually.

- [x] T031 Add `scripts/contracts/verify-generated.sh` that removes `specs/001-language-profile-onboarding/contracts/generated/`, runs compiler-only `npm run check` before both generations, regenerates from the lockfile, fails on unstaged and staged `git diff --exit-code`, fails on unexpected untracked generated files, and compares a second temp project-copy by complete generated-tree relative paths and byte hash (refs: contracts/README.md, quickstart §1, ADR-0003) (depends: T001)
- [x] T032 Complete Phase 4 structural fixture baseline under `specs/001-language-profile-onboarding/contracts/fixtures/v1/` with manifest entries for every JSON fixture: `account_access_unavailable` and all four protected operation contexts; negative context-disclosure cases; all seven onboarding event variants; all three ingestion outcomes; accepted and unchanged mutation outcomes; all 27 `ApiError` variants; capability matrices and independently supportable fallbacks including `learning_language_selector_fallback`/`default`; provider-neutral platform values `web`, `android`, and `ios`; schema-negative fixtures; and schema-valid application-negative fixtures that Phase 4 only classifies without business-logic rejection (refs: contracts/fixtures/v1/README.md, FR-SCR-007..009, FM-AUTH-008) (depends: T031)
- [x] T033 Implement `backend/crates/lewo_tests/tests/contract_typespec_schema_validation.rs` with `contract_*` test functions validating manifest integrity, valid and schema-negative fixtures, schema-valid application-negative fixtures, and the accepted local schema-store publication policy against generated JSON Schema using the pinned validator; does not implement future product/application rejection rules (refs: ADR-0003, quickstart §1) (depends: T026, T020, T032)
- [x] T034 [P] Implement `web/src/shared/contracts/` modules using the validation branch of derive-or-validate: load generated JSON Schema at the web contract boundary, validate untrusted wire payloads with AJV 2020, return bounded parser results, keep generated artifacts unedited, commit OpenAPI as SDK/documentation/future-client input without TypeScript model code generation; Phase 4 web contract tests: `web/tests/contract/fixture_validation.test.ts`, `web/tests/contract/schema_registration.test.ts`, `web/tests/contract/extension_classification.test.ts` (`web/tests/contract/firebase_token_probe.test.ts` remains the retained Phase 2 regression executed by the shared `test:contract` command) (refs: ADR-0003, FR-SCR-011) (depends: T011, T023, T031, T032)

**Checkpoint**: From the repository root, `bash scripts/contracts/verify-generated.sh` passes; from `backend/`, `cargo test --locked --workspace contract_` passes; `npm run test:contract --prefix web` passes. Generated outputs are reproducible; Rust fixture validation passes; web fixture, schema-registration, and extension validation passes; generated artifacts were not edited manually. CI wiring remains deferred.

---

