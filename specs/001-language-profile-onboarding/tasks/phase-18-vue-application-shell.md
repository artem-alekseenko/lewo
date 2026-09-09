## Phase 18: Vue Application Shell, Renderer, Resolve Client, and Submit Orchestration

**Purpose**: Runnable Vue application composing onboarding; resolve client before submit; e2e depends on root composition.

- [x] T190 [US3] Create Vue application shell files `web/index.html`, `web/src/main.ts`, and `web/src/App.vue` (refs: plan Delivery, ADR-0006) (depends: T011)
- [x] T191 [US1] Implement runtime environment validation in `web/src/app/env.ts` failing fast on missing required public configuration (refs: FR-AUTH-011, ADR-0006) (depends: T190)
- [x] T192 [US1] Implement Firebase app/auth initialization without sign-in UI in `web/src/app/firebase_init.ts` (refs: FR-AUTH-011, scope controls) (depends: T191, T023)
- [x] T193 [US1] Implement dependency injection selecting the production Firebase token provider or deterministic test adapter in `web/src/app/di.ts` (refs: FR-AUTH-011, quickstart §3–§4) (depends: T187, T188, T192)
- [x] T194 [US3] Configure Vite dev/preview settings used by Playwright in `web/vite.config.ts` and `web/playwright.config.ts` base URL wiring (refs: plan Technical Context, quickstart §4) (depends: T011, T190)
- [x] T195 [US3] Implement renderer registry and unknown/forbidden component handling in `web/src/features/onboarding/interface/renderer/registry.ts` (refs: FR-SCR-004/005, FM-SCR-001..003) (depends: T134, T034)
- [x] T196 [P] [US3] Implement role-explanation and text-notice fallback components in `web/src/features/onboarding/interface/components/{role_explanation,text_notice_fallback}.vue` (refs: FR-SCR-003, contracts screen-document) (depends: T195)
- [x] T197 [P] [US3] Implement native/learning/target selectors and baseline fallbacks including `learning_language_selector_fallback` in `web/src/features/onboarding/interface/components/{native_language_selector_fallback,learning_language_selector_fallback,target_language_selector_fallback,language_role_selector}.vue` (refs: FR-SCR-007..009, contracts learning_language_selector_fallback) (depends: T195)
- [x] T198 [US3] Implement guided fallback composition in `web/src/features/onboarding/interface/components/guided_language_profile_selection_fallback.vue` (refs: FR-SCR-009) (depends: T195, T197)
- [x] T199 [US3] Implement compact selector component in `web/src/features/onboarding/interface/components/compact_language_profile_selector.vue` (refs: FR-EXP-003) (depends: T195, T197)
- [x] T200 [P] [US3] Implement confirmation and submission components in `web/src/features/onboarding/interface/components/{language_profile_confirmation,language_profile_submission,profile_summary_fallback,submission_fallback}.vue` (refs: FR-SCR-003, contracts screen-document) (depends: T195)
- [x] T201 [P] [US3] Implement progress and validation-summary components in `web/src/features/onboarding/interface/components/{progress_indicator,validation_summary}.vue` (refs: FR-SCR-003, contracts optional sections) (depends: T195)
- [x] T202 [US3] Register guided-baseline onboarding components in the renderer registry index without introducing a router or global state library (refs: FR-SCR-004, plan UI) (depends: T196, T197, T198, T200, T201)
- [x] T203 [US3] Register the compact selector component in the renderer registry index (refs: FR-EXP-003, FR-SCR-004) (depends: T202, T199)
- [x] T204 [US3] Implement semantic action dispatch in `web/src/features/onboarding/application/action_dispatch.ts` limited to allowlisted actions (refs: FR-SCR-004/005) (depends: T195)
- [x] T205 [P] [US1] Implement language-profile form domain state in `web/src/features/onboarding/domain/language_profile_form.ts` (refs: FR-LS-001, FR-SCR-003) (depends: T034)
- [x] T206 [US1] Implement normalized local validation in `web/src/features/onboarding/domain/language_profile_validation.ts` (refs: FR-LS-007..010, FM-LS-001..003) (depends: T205)
- [x] T207 [US1] Implement OperationId lifecycle helper in `web/src/features/onboarding/application/operation_id.ts` creating the ID before document resolve (refs: FR-OFF-002, ADR-0005) (depends: T189)
- [x] T208 [US3] Implement screen resolve client in `web/src/features/onboarding/application/resolve_screen.ts` using capabilities reporting and the authenticated API client (refs: FR-SCR-006, contracts ClientCapabilities) (depends: T189, T134, T195)
- [x] T209 [US1] Implement profile API client in `web/src/features/onboarding/infrastructure/profile_api.ts` depending on `api_client.ts` (refs: contracts profile ops, FR-AUTH-010) (depends: T189, T108)
- [x] T210 [US1] Implement mutation result/error mapping in `web/src/features/onboarding/application/mutation_result_map.ts` (refs: contracts errors, FR-OFF-003/005) (depends: T209)
- [x] T211 [US1] Implement submit orchestration in `web/src/features/onboarding/application/submit_profile_mutation.ts` composing provider-neutral API client, OperationId lifecycle, screen resolve client, form validation, profile mutation client, and result/error mapping (refs: FR-OFF-002, FR-LS-002, AC-US1-003) (depends: T206, T207, T208, T209, T210)
- [x] T212 [US3] Implement event emitters in `web/src/features/onboarding/application/events.ts` for all seven event variants via the authenticated API client (refs: FR-EXP-009/010) (depends: T189, T163)
- [x] T213 [US3] Implement exposure gate in `web/src/features/onboarding/application/exposure_gate.ts` requiring visible, accessibility-tree, and operable evidence before `experiment_variant_rendered` (refs: FR-EXP-007, RISK-007) (depends: T212)
- [x] T214 [US3] Implement onboarding application controller/state machine in `web/src/features/onboarding/application/onboarding_controller.ts` with observable states resolving, rendering, editing, submitting, completed, compatibility fallback, authentication paused, reconnect required, and terminal failure; guided baseline path MUST NOT require assignment, timing anchors, events, or exposure (refs: FR-SCR-001..009, FR-OFF-006, AC-US1-003) (depends: T208, T211, T204)
- [x] T215 [US3] Implement top-level onboarding view `web/src/features/onboarding/interface/OnboardingView.vue` composing resolve client, renderer, form state, actions, and submit orchestration through the controller for the guided baseline path (refs: FR-SCR-001..009, plan UI) (depends: T214, T202, T193)
- [x] T216 [US3] Compose `OnboardingView` into `web/src/App.vue` and boot the application from `web/src/main.ts` without importing or invoking any service-worker module (refs: plan Delivery, ADR-0006) (depends: T215, T190)
- [x] T217 [US3] Extend onboarding controller and `OnboardingView.vue` to compose event emitters and the exposure gate for experiment-capable documents after the guided baseline path works (refs: FR-EXP-007/009/010, RISK-007) (depends: T214, T215, T212, T213)
- [x] T218 [P] [US5] Add presentation styles with logical CSS properties in `web/src/features/onboarding/interface/styles/onboarding.css` sufficient for WCAG layout without introducing a new styling architecture (refs: FR-A11Y-001/008/009) (depends: T195)
- [x] T219 [P] [US3] Implement component-level contract tests in `web/tests/contract/screen_components.test.ts` (refs: ADR-0003, AC-US3-001) (depends: T202, T203)
- [x] T220 [P] [US3] Implement `web/tests/component/screen_fallbacks.test.ts` proving unsupported required sections use declared fallbacks and forbidden actions never execute (refs: AC-US3-001, FM-SCR-002/003) (depends: T195, T197)
- [x] T221 [P] [US3] Implement `web/tests/component/onboarding_root_flow.test.ts` covering controller states for loading/error/reconnect/fixed-safe-fallback against the composed root view (refs: AC-US1-003, FR-SCR-009) (depends: T215, T214)
- [x] T222 [US1] Implement Playwright online onboarding e2e `web/tests/e2e/onboarding-online.spec.ts` creating LanguageSet v1 through the composed Vue application against the guided backend started with exact command `cargo run -p api_runtime --bin guided_server`, using the fake auth token provider (refs: AC-US1-003, quickstart §4) (depends: T216, T211, T208, T188, T111, T194, T142, T122)
- [ ] T223 [P] [US3] Implement `web/tests/contract/oversized_screen_document.test.ts` proving the client invokes fixed safe local fallback when an invalid oversized ScreenDocument is encountered (refs: FR-SEC-002, FM-SCR-003) (depends: T195, T034)
- [ ] T224 [US3] Verify `npm run build` succeeds for the guided Vue application (without service-worker registration) and record the build command in `web/package.json` (refs: plan Delivery) (depends: T216, T011)

**Checkpoint**: Online guided first-save e2e against the composed App passes.

---

