## Dependencies and Execution Order

### Phase dependencies

```text
P1 → P2 → P3 → P4
P1 → P5 → P6 → P7 → P8
P2(JWT/probes) → P9 → P10 → P11 → P12 → P13 (guided + feature bootstrap + guided_server)
P13 → P14 (experiment bootstrap/extension) → P15 → P16 (outbox protocol + analysis worker)
P2(Firebase web) → P17 → P18 (Vue shell; npm build before SW) → P19 (SW registration) → P20 (procedures only)
P12+P13 guided routes → P21 → P22 (full composition extends guided) → P23 (RC image) → P24 → P25 → P26
P23 RC image + smoke → P25 local browser execution + external Safari/AT handoffs → P26 browser gate status
All quickstart suites → P24 filter-discovery wiring → P25 filter-discovery execution
```

### Guided MVP (dependency-complete)

Phases **1–13** including feature-configuration bootstrap, application-layer read/resolution services, guided ScreenDocument resolution, **runnable guided backend** (`guided_application.rs` + `guided_server` via `cargo run -p api_runtime --bin guided_server`) and feature seed migration, and guided-route security controls; Phase **17** token provider; guided subset of Phase **18** (Vue shell, resolve-before-submit, controller/view without event/exposure/SW wiring, guided `npm run build`, online e2e against guided server). Identity/profile audits wired into use cases. Excluded: experiment extension (P14), events/exposure (P15), outbox/analysis (P16), service worker (P19), offline, retention/full composition, and post-image browser evidence. No MVP task depends on an omitted phase.

### User story order

1. **US1**: Phases 11–12 + token provider + guided Vue/online path + guided server.
2. **US2**: Profile change/race/catalogue-immutability tests in Phase 12.
3. **US3**: Phases 13–16 + renderer/events (experiment after guided).
4. **US4**: Compaction/resurrection in Phase 12; offline Phase 19; analytics-fault suite.
5. **US5**: Phase 20 procedures + Phase 25 locally executable browser evidence and explicit external Safari/AT release handoffs.

### Parallel examples

```text
# After identity repositories exist (before shared mod.rs registration):
parallel repository implementation files, then sequential registration

# After guided endpoint + guided_server:
screen_document_* suites in parallel

# After experiment extension:
experiment_assignment_* suites
```

---
