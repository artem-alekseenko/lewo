# Implementation Plan: Runtime Image Security and Verification

**Feature**: `016-runtime-image-security-verification` | **Branch**: `main` (authoring checkout; execution branch selection remains separate)
**Date**: 2026-12-19 | **Spec**: [spec.md](spec.md)

**Input**: Accepted and clarified specification from `specs/016-runtime-image-security-verification/spec.md`.

## Summary

Establish current local security, dependency and runtime compliance for the final application image. Correct the confirmed race between mutable reference resolution, archive selection and digest attribution in the existing image checks. Use the active policy to review exceptions and remediate only demonstrated current violations. Build and scan one identified candidate per distinct build input set, preserve the scanned image for the supported local startup/stop procedure, and run final source and dependency regression checks on matching inputs. Record all outcomes with reproducible redacted evidence. FR-001–FR-014, AC-US1-001–AC-US4-002 and SC-001–SC-005 remain the acceptance authority.

The technical design is resolved in [research.md](research.md). Execution prerequisites remain to be confirmed in the authorized context. In particular, the current shell cannot access Docker and the existing Temporal declaration authority cannot cover all mandatory checks; see R3 and the execution decision below.

## Technical Context

**Language/Version**: Existing Bash verification scripts and Python standard-library evaluators/tests. Current application build pins Rust 1.100.1 (root rust-toolchain), Node.js 26.14.0 (web manifest and CI), with locked Cargo and npm inputs. Existing cargo-chef production build stage remains in use.

**Primary Dependencies**: Current default `cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd`, pinned Rust and Node builder images, PostgreSQL 19.0 and existing collector. Existing Trivy 0.76.2 and Syft v1.57.2 digest-pinned container fallbacks, cargo-audit 0.22.2 and cargo-deny 0.20.2. Actual versions and feed metadata recorded at execution. No speculative dependency changes.

**Storage**: Existing disposable Compose PostgreSQL volume, Docker image store and temporary archives for checks. Redacted evidence in a feature-owned verification record and existing authorized durable artifact references. No new persistence.

**Testing**: Existing deployment Python unittest suites, actual final-image scan and inventory, dependency advisory/license gate, current CI command suites for contracts, Rust and web, both quickstart filter modes, local runtime and shutdown checks. See [quickstart](quickstart.md) and risk matrix.

**Affected Platforms**: Backend and built web client on the final Linux application image; current production CI uses linux/amd64. Android and iOS consume unchanged shared contracts; no platform implementation change.

**Project Type**: Existing Rust modular monolith with bundled Vue web client and explicit one-shot admin/migration executables in a minimal multi-stage image.

**Performance Goals**: N/A for new capacity or latency target per spec. Validate existing smoke windows and bounded lifecycle contract. Normal CPU execution; reuse available build/test caches and valid evidence on matched inputs. No new benchmark.

**Constraints**: Preserve policy thresholds and exact reviewed exceptions, secret redaction, application entrypoints, base/build/dependency pins except demonstrated required fixes, accepted historical artifacts and existing delivery model. Keep verification local and authorized, and CI/release distinct. Do not assume state survives isolated task workspaces. No new tool platform or release action.

**Scale/Scope**: One final application image per build-input set and one disposable local smoke environment; all current findings and exceptions; current authoritative regression suite covering 23 quickstart filters, actual counts recorded on selected revision. Four shipped Rust binaries and web assets; load-test fixture target excluded.

**Module Boundaries**: `deploy/scripts/` owns image and dependency verification. `deploy/Containerfile` and Compose own runtime packaging and topology, backend application modules own their behavior, web owns client rendering. Existing CI owns trusted publication. Orchestrator gate authority remains unchanged.

**External Contracts**: Existing TypeSpec in [onboarding contracts](../001-language-profile-onboarding/contracts) and [registration/account policy contracts](../004-registration-account-policy/contracts), unchanged HTTP/screen/client versions and compatibility behavior. No new wire contract, no competing definitions. Existing command arguments, report locations, candidate manifest and digest promotion interfaces preserved.

**Offline and Time Rules**: No changes to client operation IDs, synchronization/conflicts, caching, expiry or server-time semantics. Offline regression remains in existing suite. Verification uses recorded UTC times and refreshed advisory data (R2); unavailable advisory retrieval blocks affected checks.

**Security and Privacy**: Least privilege exact runtime UID/GID, read-only filesystem and runtime-only secrets; actual evidence must bind to image identity. Preserve policy, authentication/ownership/input bounds and application privacy protections. No child data, prompt data, personal data or production credentials used; redacted evidence only. FR-003–FR-009.

**Observability**: Existing tool logs and feature record correlate source, image, tools and policy and show check outcome and error reason, counts by status and severity/exception. No production telemetry changes, no unbounded labels or new alerts. A blocking finding, invalid identity or missing required result blocks local pass.

**AI and Cost**: N/A for application AI, media, paid operations and evaluations. Zero new paid infrastructure. Existing local verification resources; no cost attribution changes.

**Compatibility and Migration**: Maintain current application and client contracts, generated output, deployment entrypoints and reviewed version gates. Existing database migration/role/catalogue order is tested in disposable data; no schema/content or client migration. Any demonstrated dependency update requires applicable compatibility checks. Revert/replace unsuitable local corrections and reverify; production rollback remains governed by existing runbook.

**Delivery**: Multi-stage distroless image, non-root 65532:65532, same production-stage app in container and Compose, actual image ID from daemon and matching archive config ID, health/readiness, graceful shutdown, explicit migrate/import and no fixture binary. Existing PostgreSQL/collector local topology and supported synthetic config. Preserve prebuilt registry manifest verification and rollback policy.

**Accessibility and Localization**: Web packaging and shared contract regression; native Android/iOS unchanged. Existing locale/Unicode, assistive/UI behavior remain in force, focused tests only if remediation affects a behavior.

## Constitution Check

*Gate results before Phase 0 and after Phase 1. PASS refers to design compliance, with implementation verification reserved for execution. All applicable obligations trace to the accepted spec and design artifacts.*

| Principle Area | Gate | Status (before research / after design) | Evidence |
| --- | --- | --- | --- |
| Domain model | Canonical concepts kept separate, Meaning and LanguageSet invariants | PASS / PASS | [spec DM-001–002](spec.md#domain-model-impact-mandatory), [data model](data-model.md#canonical-and-compatibility-boundaries); existing regression |
| TypeSpec contracts | Existing canonical sources, pinned generation, stable output and CI drift gate | PASS / PASS | [spec contract impact](spec.md#contract-and-compatibility-impact-mandatory), [quickstart §5](quickstart.md#5-final-source-regression-gates) |
| Backend-driven UI | Semantic allowlists and capability fallbacks preserved | PASS / PASS | [spec contract impact](spec.md#contract-and-compatibility-impact-mandatory); no screen changes, existing contract tests |
| Experiments | Flag/assignment/exposure behavior | N/A - no experiment changes / N/A - no experiment changes | [spec Experiment Impact](spec.md#experiment-impact-mandatory) |
| Modular architecture | Existing monolith and owner boundaries preserved | PASS / PASS | FR-001, FR-006, FR-014 in [spec](spec.md); [source structure](#project-structure), architecture checks |
| Learning core | Reproducibility and canonical state | PASS / PASS | DM-001–002, [data model](data-model.md#canonical-and-compatibility-boundaries); unchanged rules, current regressions |
| AI dependency | Provider-neutral stages, acceptance and operation records | N/A - no application AI operation or change / N/A - no application AI operation or change | [spec AI impact](spec.md#ai-and-infrastructure-cost-impact-mandatory) |
| Offline and idempotency | Existing mutation, synchronization, caches and time | PASS / PASS | [spec Offline Behavior](spec.md#offline-behavior-mandatory); current quickstart offline tests |
| Security and child safety | Least privilege, validation, auth/ownership, data rights and audit, child safety | PASS / PASS | FR-002–007, FR-009, FR-011–014; [research R1/R2](research.md); [spec Security](spec.md#security-privacy-and-child-safety-mandatory); no child-data changes |
| Observability and cost | Redacted correlation, bounded counts and paid-operation impact | PASS / PASS | FR-011–012; [data model](data-model.md); [spec observability and cost](spec.md#observability-requirements-mandatory) |
| Risk-based testing | Tests map to risks, requirements, failures and compatibility | PASS / PASS | [spec Test Strategy](spec.md#test-strategy-mandatory); risk matrix below |
| Container delivery | Non-root, health/lifecycle, immutable ID, compatible local topology and migrations | PASS / PASS | FR-001–003, FR-009–010, FR-014; [research R1/R4](research.md), [quickstart §3–4](quickstart.md#3-build-and-verify-the-selected-image) |
| Accessibility and localization | Shared and native platform impact explicit | PASS / PASS | [spec Accessibility and Localization](spec.md#accessibility-and-localization-mandatory); web and shared contract evidence, no new native/UI behavior |
| Simplicity and ADRs | Existing design, no added infrastructure, ADR trigger assessment | PASS / PASS | FR-006, FR-014; [research R1–R4](research.md), architecture decision below |

No constitution violation or amendment required. Pre-research and post-design gates pass. Missing verification permissions and unsupported task declarations remain execution prerequisites under current policy, not a waiver.

## Design and Verification

**Architecture decisions** — Reuse [ADR-0006](../001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md) for the combined runtime and supply-chain boundary, and existing contract/trust ADRs for regression. Correct reference resolution within that boundary. Use one small shared archive-config identity check in existing deployment scripts, existing report formats and one captured full image ID at scan call sites. Do not introduce new report schema, architecture, providers, persistence, module/data owner, deployment units, trust boundary or infrastructure. All changes can be reversed locally without migration or coordinated release. Constitution XIV triggers no new ADR. R1 details alternatives and why simple tag re-inspection is insufficient.

**Domain and failure behavior** — See [data-model.md](data-model.md) for identities, evidence validation and transitions. App domain unaffected. FM-001/002/006 reject mismatched or missing evidence, refresh failure and unavailable prerequisites; FM-003/004 retain policy/regression failures until corrected or blocked; FM-005 preserves local data and refuses unsafe runtime verification. No transient artifact crosses execution boundaries by assumption.

**Contract pipeline** — No new external interfaces. Keep canonical TypeSpec, schemas, client capabilities, error/version and fallback rules. Use `scripts/contracts/verify-generated.sh` with pinned Node and existing package locks; require zero unexplained generated drift, existing fixture/consumer tests and relevant CI wiring checks. If a genuinely demonstrated correction unexpectedly requires a breaking contract or new architecture, it is outside this feature scope and requires separate specification. No generated artifact edits. No contracts directory needed for internal evidence binding; [data model](data-model.md) identifies existing formats.

**Compatibility and rollout** — Local verification only. Preserve current image commands, flags, filenames, environment selection via LEWO_APP_IMAGE, release manifest/SBOM checksum and verified publication tag. Apply existing migration/role/catalogue procedures in their current order with disposable database. Maintain existing clients' versions and shared contracts. No data migration or deployment, no changes to production. FR-006 governs any correction/remediation; new image inputs require final image revalidation, policy-only change permits reuse of exact image with fresh evaluation. Historical records remain unchanged.

**Trust and privacy** — Verification is authorized maintainer/runner work; the executor only owns the assigned task, validator its required command outcomes, and accepted evidence only exists under current authority. Do not treat mutable tag, prior file or executor assertion as authoritative identity or validator evidence. Hash the saved config member without displaying its content; validate schema/severity and exact policy tuples; preserve existing scanner sanitization and no host secret mount, use synthetic runtime credentials, no learner/child data or consent impacts. Existing rate, auth/ownership/rights security behavior covered by regressions. Data retention for redacted evidence follows feature acceptance history; no new application data retention rules.

**Offline recovery** — No client/offline changes. Record explicit times, preserve input identity across retries and invalidate stale evidence. Retry only with actual prerequisite restored or through existing authorized alternative; record any failed attempt.

**AI quality and spend** — N/A, no AI capability or provider, dataset or judge operation is introduced. No new infrastructure or paid application operation. All checks run at normal CPU speed.

**Signals and performance** — SC-001–005: one verified image identity per final attempt, zero blocking security/dependency findings or unjustified exceptions, all required regression and supported startup/stop checks pass, all findings/checks dispositioned, historical artifacts untouched. Evidence includes tool/version, source/policy/image ID, UTC advisory refresh and outcomes, exact commands/exit statuses with references. Health probe 90s and one-shot wait 120s defaults; existing runtime lifecycle bound 30s drain with bounded flush. Confirm actual graceful shutdown via existing behavior/tests and local process observations. No new metrics, traces, alerts or workload.

**Experiments** — N/A, no experiment or flag changes.

**Platform matrix** — Current Linux final application image and same-origin built web assets; shared contracts and regression cover existing web/native compatibility. No new locale, direction, script, accessibility or native behavior. No new platform suite unless a demonstrated correction affects that behavior.

**Operations** — [Research R3](research.md#r3--execution-prerequisites-and-authority-fr-008fr-014) records actual CLI versions, default/available product Node, Docker permission failure, missing local scanners and unverified network. Before running, prove actual authorized daemon/registry/advisory and test prerequisites in the selected context. Guard the fixed Compose project/volume 8080 occupancy and use an existing disposable local environment. The build root and runtime Compose use the same selected final app, with PostgreSQL and collector as pinned support services. Run final image-specific checks in one context wherever possible and capture evidence before cleanup. Use the current verified registry manifest relation only when already available. No push, CI invocation or deployment during planning.

### Ordered implementation and verification approach

1. **Prerequisites and identity baseline** (FR-001–003, FR-011–014, FM-001/002). Establish source/lock/policy fingerprints and actual verification-runner authority, pinned local toolchain, isolation of build and runtime data, existing evidence location and usable feeds. Select the execution route under AGENTS.md. If required prerequisites cannot be obtained, record blocker at the affected boundary.
2. **Correct confirmed verification defects** (FR-002–004, FR-009, FR-013). In existing recorder/wrappers resolve a full ID once, inspect by ID and export by ID, validate the single exported image config's SHA-256, use existing scanner input formats. Pass one immutable ID to shared CI checks at step scope and preserve the tag for existing publish logic. Retain per-attempt output isolation and prevent stale publication. Add focused identity/negative tests using existing stubs, including tag retarget, missing/ambiguous/mismatched archive, root/invalid digest and status/redaction failure cases. Capture bounded advisory metadata before cleanup if existing output lacks it. For runtime, use existing topology and smoke procedure supplemented by targeted inspect/actual process evidence; correct only demonstrated gaps required to produce evidence. No application or dependency change planned at this point.
3. **Resolve demonstrated dependency findings first** (FR-005–008). Execute existing dependency advisory/license check, capture redacted results, review actual failures and development-only output. If required, make a minimal compatible pinned correction and run its owning gate/targeted tests. Finish applicable dependency corrections before expensive build; avoid broad updates.
4. **Build, scan, review** (FR-001–006). Build a candidate with the default production stage. Record exact ID and validate archive identity, run the vulnerability scan with refreshed data, inventory actual installed versions and inspect relevant shipped executables/protocol exposure. Review both current exceptions and all report findings. Use already produced inventory/report if valid for this ID and source. Correct only a confirmed violation. If correction changes build inputs, invalidate the old image-specific claims, rebuild once for the corrected input set, rescan with fresh advisory context; if policy-only, retain the same image and rescan under final policy. Keep historical evidence unchanged and record unresolved findings. Complete final secret scans and all three SBOMs on final applicable inputs without unnecessary repeats.
5. **Runtime and regression verification** (FR-008–010). Verify scanned image and actual app/one-shot IDs, configured exact user, observed effective UID/GID, read-only configuration, ordered PostgreSQL/role/migrate/catalogue initialization, /live, /ready, served client assets and supported stop. Preserve local data. Execute current complete required source regression entry points on final source/lockfiles including both filter modes and contract drift. Run targeted regressions after a correction, full relevant checks once on final inputs; any actual later change requires affected reruns based on source, image and policy identities. Do not suppress mandatory validator checks to avoid repetition; use existing caches within authorized context.
6. **Review and retain current evidence** (FR-011–014). Compile feature-owned record, reference existing authorized reports and newly generated redacted evidence. Reconcile digest, source, policy, tool/advisory metadata, findings and check outcomes. Keep local verdict blocked if any mandatory check remains unavailable or blocking. Distinguish external CI policy obligation and production qualification. No need to rebuild an unchanged verified image for documentation-only acceptance record; identify the exact tested source and verify unchanged applicable input hashes.

This is an ordering of verification dependencies and design changes, not a frozen task graph. Do not freeze hypothetical remediation tasks before findings are established. If a required build or dependency modification emerges, select the smallest appropriate correction under the accepted scope and repeat affected checks. If it requires a follow-up accepted plan or new execution authority, use the existing prospective authoring policy.

### Execution route and open prerequisites

| Area | Design decision and present status |
| --- | --- |
| Supported Temporal gates | Current tokens include build, digest, smoke, quickstart run, fixed Cargo/web checks and narrowly named deployment unittests. Use only admitted gates, canonical validator report and assigned-task authority; do not rely on transitory images or overwrite historical accepted evidence. |
| Mandatory checks lacking declarations | Live secret/vulnerability scans, SBOM, dependency-advisory gate, exact full suite and other focused deployment tests lack the required frozen command declarations (R3). The fixed Cargo “workspace” token runs architecture_ rather than the full all-feature suite. Do not declare unsupported checks or extend authority in this feature. Direct local verification under the existing authorized mechanism is the simplest complete route. In a hybrid route, only independently acceptable supported tasks use Temporal, and required local verification has a separately authorized direct session. |
| Actual local environment | Docker reachability in current authoring shell denied; future trusted worker/authorized local context must prove access and safe disposable volume. Product Node 26.14.0 exists but is not shell default. Local Trivy/Syft absent; pinned fallback retrieval and advisory feed access unverified. No implementation claim. |
| Owner decision | Select direct local execution or supported hybrid execution with separately authorized direct verification before creating a runnable graph or beginning implementation; existing workflow requires explicit choice for direct product implementation. No entirely Temporal task graph is claimed compatible. Authorization for external CI remains distinct. |
| Conditional findings | Real vulnerabilities, exception applicability, official fix availability, actual scanner DB metadata, process observation method availability and lifecycle outcomes require execution. They are evidence-dependent checks with defined pass/fail/blocked behavior, not open product design choices. |

No new orchestration component or permission change is planned. The current technical design is complete; an unconditional Temporal handoff is blocked by the missing declared gates and the unproven runtime context. Task authoring must respect the selected execution route, the existing task size rules and the final Compatibility Gate before freezing any tasks.

### Risk-based test strategy

| Story, FR/AC/DM/FM/SC or risk | Level and rationale | Fixture, dataset or matrix | Observable pass/fail evidence |
| --- | --- | --- | --- |
| US1, FR-001–003, AC-US1-001, FM-001/002, SC-001 | Unit + wrapper integration; immutable identity and safe archive validation, actual production build | Docker inspect/save stub with A/B tag retarget; one config valid, wrong hash, missing/ambiguous member, no output; actual final image | ID passes through inspect/export/scan, config hash matches, mismatch rejected before invocation, malformed/stale output fails |
| US1, FR-003–006, AC-US1-002–003, FM-002/003, SC-002 | Existing policy evaluator tests and current live security checks | All severity/exception tuple cases, scanner failures/invalid report, existing secret rules, actual DB data, inventory and ELF/protocol review | Current refresh provenance, zero blocking findings after valid exact exceptions, complete redacted reports and decisions |
| US2, FR-007, AC-US2-001, FM-004, SC-002 | Advisory/license, reviewed-version gate, dependency-specific compatibility | Locked Cargo & web inputs, existing audit/license tests and exact-version probe data; JWT, PostgreSQL, schema/Firebase checks if relevant changed gate | Advisory/license/gated-version checks pass; development findings triaged; compatibility evidence refreshed |
| US2, FR-008, DM-001, AC-US2-002, FM-004, SC-003 | Current contract, architecture, Rust, web, quickstart and CI script wiring tests | Both pinned contract projects, current Rust workspace/all features, web lockfile and exact 23 filter registry; existing CI and deployment Python tests | Zero generated drift, all required suites/filter discovery and execution pass on applicable inputs |
| US3, FR-009–010, AC-US3-001–002, FM-005, SC-003 | Local end-to-end and lifecycle, existing smoke/packaging tests | Disposable Compose, exact scanned image, required app/one-shots, synthetic config, PostgreSQL, collector, health, asset and stop observations | Exact IDs and numeric non-root config/effective user/group, read-only settings, ordered startup, both probes, client serving and clean stop within existent contract |
| US4, FR-011–014, AC-US4-001–002, FM-001/006, SC-004–005 | Evidence review and negative wrapper/CI tests | Current/superseded attempts, stale reports, new image ID/source/policy, unexecutable check, historical accepted files | All current required commands/results and findings traceable; unavailability explicitly blocked; accepted evidence preserved |

See [spec omitted-test rationale](spec.md#test-strategy-mandatory). Current suites retain domain/property where present, database/migration, contracts, offline/sync, security and fault-injection evidence. New load, backup/restore, application AI, A/A, standalone accessibility/locale and native requalification are outside stated risks for unchanged behavior; regression coverage applies and focused tests are required if remediation changes affected behavior. No test execution during planning.

## Project Structure

### Documentation (this feature)

```text
specs/016-runtime-image-security-verification/
├── spec.md                  # accepted specification
├── checklists/requirements.md
├── plan.md                  # this design
├── research.md              # inspected evidence, decisions and limits
├── data-model.md            # verification evidence relationships
└── quickstart.md             # planned authorized verification guide
```

No new external interfaces or Constitution XIV ADR triggers; existing contract sources and ADRs linked above. The feature's future verification record belongs here. Task graph and baseline belong to the separately authorized task-authoring stage.

### Source Code (repository root)

```text
deploy/
├── Containerfile             # existing application build; only demonstrated fix
├── compose.yaml              # existing runtime topology
├── SECURITY_SCAN_POLICY.md   # review existing exact exceptions based on findings
└── scripts/
    ├── record-image-digest.sh
    ├── image-vuln-scan.sh / image_vuln_scan.py
    ├── secret-scan.sh / secret_scan.py
    ├── generate-sbom.sh
    ├── dependency-advisories.sh / dependency_advisories.py
    ├── smoke-local.sh
    ├── verify-quickstart-filters.sh
    └── test_*.py             # existing owning regression suites and focused extensions
.github/workflows/check-image.yml
compose.yaml
README.md
backend/                      # locked current workspace and existing tests
web/                          # locked current web build and existing tests
scripts/contracts/verify-generated.sh
specs/001-language-profile-onboarding/contracts/
specs/004-registration-account-policy/contracts/
agent-orchestration/          # existing authority; read-only for this design
```

**Structure Decision** — Planned minimal changes are confined to existing verification wrappers, their shared archive identity check and focused tests, the shared image workflow invocation/wiring tests, and confirmed relevant current documentation. Runtime base, dependencies, policy exception entries and operational scripts change only if current evidence establishes the requirement. Preserve application modules and all accepted plans, including feature 009.

## Complexity Tracking

N/A. No constitution violations, authority expansion, new architecture or ADR exception required.
