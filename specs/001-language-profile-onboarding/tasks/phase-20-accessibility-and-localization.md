## Phase 20: Accessibility, Localization, and Browser/AT Procedure Preparation

**Purpose**: US5 automated a11y/locale plus browser/AT procedure templates only; execution waits for the RC image.

- [x] T236 [P] [US5] Implement i18n catalogs in `web/src/shared/i18n/` consuming ScreenDocument message IDs with plural/number formatting (refs: FR-A11Y-006/007/010, ADR-0003) (depends: T195)
- [x] T237 [US5] Implement focus management in `web/src/features/onboarding/interface/focus.ts` (refs: FR-A11Y-002..005) (depends: T195)
- [ ] T238 [US5] Implement RTL logical reading/focus behavior in `web/src/features/onboarding/interface/rtl.ts` coordinated with `onboarding.css` (refs: FR-A11Y-008/009) (depends: T218, T236)
- [ ] T239 [P] [US5] Implement `web/tests/accessibility/onboarding_a11y.test.ts` for guided/compact/fallback WCAG 2.2 AA automated checks (refs: FR-A11Y-001, AC-US5-001/002, RISK-015) (depends: T237, T196, T198, T199, T203)
- [ ] T240 [P] [US5] Implement localization/RTL/NFC/script/region e2e `web/tests/e2e/localization.spec.ts` against the composed Vue application (refs: AC-US5-003/004, FR-LS-011, quickstart §9) (depends: T238, T222)
- [ ] T241 [US5] Configure automated Playwright projects in `web/playwright.config.ts` for Chromium, Firefox, and WebKit as supporting automation only (refs: FR-A11Y-011, CL-002) (depends: T194)
- [ ] T242 [P] [US5] Prepare real Chrome and Edge latest-two-major evidence procedure and result schema in `artifacts/browser/chrome-edge-procedure.md` (execution records are produced only after the RC image exists) (refs: FR-A11Y-011, CL-002, RISK-015) (depends: T241)
- [ ] T243 [P] [US5] Prepare Firefox latest-two-major evidence procedure and result schema in `artifacts/browser/firefox-procedure.md` (execution records are produced only after the RC image exists) (refs: FR-A11Y-011, CL-002) (depends: T241)
- [ ] T244 [P] [US5] Prepare real Safari latest-two-major evidence procedure and result schema on macOS or an approved provider in `artifacts/browser/safari-procedure.md`, stating Playwright WebKit is supporting only (execution after RC image) (refs: FR-A11Y-011, research §14 Safari gate) (depends: T241)
- [ ] T245 [P] [US5] Prepare assistive-technology evidence procedure and result schema in `artifacts/browser/assistive-technology-procedure.md` requiring exact browser, version, OS, and AT names (execution after RC image) (refs: FR-A11Y-002..005, AC-US5-002, quickstart §9) (depends: T239)

**Checkpoint**: Automated a11y/locale suites pass; browser/AT procedure schemas exist without claiming execution evidence.

---

