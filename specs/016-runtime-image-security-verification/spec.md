# Feature Specification: Runtime Image Security and Verification

**Feature Branch**: N/A (authored in the caller's checkout; independent feature 016)
**Created**: 2026-12-19
**Status**: Ready for planning
**Input**: Establish current, reproducible security, dependency and operational verification evidence for the Learning Words application runtime image. Remediate demonstrated violations and preserve the existing delivery architecture and historical feature 009.

## Clarifications

### Session 2026-12-19

- Q: Which verification is required locally and how does it relate to external CI? → A: All feature-local checks are mandatory. Existing repository CI obligations retain their authority and require separate authorization for external execution.
- Q: How is advisory database freshness established? → A: Use the existing scanner and audit update behavior, require refreshed data for final verification, and record provenance. Apply any authoritative freshness rule; the existing policy establishes no numeric database-age threshold.
- Q: What can a Temporal task rely on across isolated workspaces? → A: Verify prerequisites and artifact availability within the assigned task and its authorized validation context. Use existing authorized evidence mechanisms and record unavailable required checks as blocked.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Verify the current final image (Priority: P1)

As the maintainer, I want to establish whether the actual application image built from the current source satisfies the security policy, so I can make an informed acceptance decision.

**Why this priority**: Changes to base packages, application dependencies and build stages invalidate the assumption that earlier security results still apply.

**Independent Test**: Build the current default application image with the supported local build, inspect its identity and execute the existing image security checks and inventory generation. Review findings against the current policy.

**Acceptance Scenarios**:

1. **Given** a newly built final application image, **When** the maintainer records its immutable identity and scans it, **Then** the vulnerability report, image secret scan and software inventory are attributable to that exact image, with the evaluated policy and scan inputs identified.
2. **Given** a tag changes between inspection and scanning, or a scan fails to produce a usable current report, **When** verification evaluates the attempt, **Then** it rejects any success claim based on an ambiguous image or leftover report.
3. **Given** findings of different severities and existing version-specific exceptions, **When** the maintainer evaluates the scan, **Then** all findings remain visible and the blocking decision follows the current policy, using only applicable, justified exceptions.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: All final-image evidence refers to one verified immutable application image identity per run (FR-001–FR-003).
- **AC-US1-002**: Zero unexcepted HIGH or CRITICAL findings and zero unexcepted repository or image secret findings are required for security acceptance. All other reported vulnerabilities are accounted for (FR-004–FR-006).
- **AC-US1-003**: Every current vulnerability exception has a recorded applicability and justification decision. Zero obsolete, mismatched or unjustified exceptions are retained for acceptance (FR-005).

---

### User Story 2 - Verify dependencies and compatibility (Priority: P1)

As the maintainer, I want current dependency, license and regression results for the source used to build the image, so security remediation and previous toolchain upgrades cannot silently break supported behavior.

**Why this priority**: An acceptable OS package scan alone cannot establish sound application dependencies or preserve authentication, persistence and client compatibility.

**Independent Test**: Run the applicable existing dependency verification and regression entry points on the selected source revision and its locked dependencies.

**Acceptance Scenarios**:

1. **Given** the current locked dependency graph and pinned toolchains, **When** the dependency checks run, **Then** the applicable advisory, license and reviewed-version checks pass under their current policies and development-only advisory output is triaged.
2. **Given** the current build pipeline and dependency resolutions, **When** contract generation, backend and web regression checks run, **Then** required generated contracts and supported behavior remain compatible.
3. **Given** the authoritative quickstart acceptance filters, **When** discovery and filtered execution run, **Then** every intended suite is selected and successfully executed without unexpected selector matches.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: Zero blocking dependency advisory, license or reviewed-version violations (FR-007).
- **AC-US2-002**: All applicable regression checks succeed with zero unexplained generated-contract drift and zero missing or unexpectedly matched quickstart tests (FR-008).

---

### User Story 3 - Verify local runtime operation (Priority: P1)

As a local developer, I want to start the verified image using the documented quickstart, so I can rely on the same application artifact for development and security verification.

**Why this priority**: A clean security result is insufficient if the image cannot start with the required least-privilege settings or perform its normal application duties.

**Independent Test**: Follow the root README local run procedure in an isolated disposable local environment using the inspected application image.

**Acceptance Scenarios**:

1. **Given** the final image and local synthetic configuration, **When** the supported Compose startup runs, **Then** PostgreSQL becomes healthy, migration, login-role initialization and catalogue import succeed in their required order, and the application serves the same-origin client and responds successfully to liveness and readiness probes.
2. **Given** the running local application and its one-shot containers, **When** the maintainer inspects the configured and actual runtime identities, **Then** the application image is configured as UID/GID 65532:65532, and application processes run with that non-root identity and the required read-only filesystem configuration.
3. **Given** a verification stack started successfully, **When** the supported stop procedure runs, **Then** the stack stops and the application shuts down within its documented lifecycle contract.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: The running application and application-image startup one-shots use the verified image ID and required numeric non-root identity. The observed serving process UID and GID are both 65532 (FR-009).
- **AC-US3-002**: All required startup stages complete successfully, both health probes succeed within the supported smoke-check windows, the built client is served, and the supported stop procedure succeeds (FR-010).

---

### User Story 4 - Review reproducible evidence and unresolved findings (Priority: P1)

As the maintainer, I want a durable verification record and explicit final disposition, so I can distinguish a successful verification from an incomplete or noncompliant candidate and reproduce the relevant checks later.

**Why this priority**: Historical reports and a successful build alone cannot establish current compliance.

**Independent Test**: Review the feature's evidence from a completed or blocked verification attempt and reconcile each required check with its input identities, outcome and supporting artifact.

**Acceptance Scenarios**:

1. **Given** a successful verification, **When** the maintainer reviews the record, **Then** every required check has current, reproducible evidence and the selected image meets all applicable acceptance conditions.
2. **Given** a blocking vulnerability, invalid exception, failed check or unavailable prerequisite, **When** verification concludes, **Then** the record identifies the issue, affected artifact, blocking status, evidence, attempted remediation and outstanding work.
3. **Given** remediation changes source, dependencies, policy or the image, **When** the maintainer reviews the resulting candidate, **Then** the applicable results refer to the resulting inputs and superseded evidence is identifiable.

**Measurable Acceptance Criteria**:

- **AC-US4-001**: Every required check has a traceable terminal disposition and evidence reference. Every reported finding is dispositioned, including non-blocking findings (FR-011–FR-013).
- **AC-US4-002**: A successful compliance verdict requires all mandatory checks to pass on the final applicable inputs. Unresolved blocking findings, missing checks or stale evidence prevent that verdict (FR-012–FR-014).

## Requirements *(mandatory)*

### Functional Requirements

The starting scope is the source at revision `a5bde06e591d33bdb3cef44ea3dbb57531b6a3e5`. Establish the verification baseline from the selected execution revision and the policies effective on that revision. The following are observations from repository inspection during specification authoring. They identify the checks that need current evidence.

| Area | Current repository evidence and implication |
| --- | --- |
| Historical feature 009 | [Verification](../009-ci-repair/verification.md) records the 2026-11-28 candidate image ID, a different Debian 13 base pin and four then-unresolved findings. Its [task list](../009-ci-repair/tasks.md) and [completion baseline](../009-ci-repair/development-baseline.json) have their own historical authority. |
| Final image | [Containerfile](../../deploy/Containerfile) pins `gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd`. Commit `6a60af1` changed the base and removed the two historical libc6 exceptions. The default production stage contains four Rust executables and built web assets. The separate k6 fixture target is outside the application artifact. |
| Policy | [Security scan policy](../../deploy/SECURITY_SCAN_POLICY.md) is authoritative. Commit `960c6e4` clarified non-blocking UNKNOWN findings. The current exception block contains two OpenSSL CVEs, both scoped to `libssl3t64 3.5.9-1~deb13u1`. Their justification requires current corroboration. |
| Image identity | [Digest recorder](../../deploy/scripts/record-image-digest.sh) and [vulnerability scanner](../../deploy/scripts/image-vuln-scan.sh) inspect the selected reference. The scanner separately saves that reference and supplies the previously inspected ID to its evaluator. A mutable tag can resolve differently across those operations. The [secret scanner](../../deploy/scripts/secret-scan.sh) and [SBOM generator](../../deploy/scripts/generate-sbom.sh) also accept an image reference. Establish the identity of the actual scanned and inventoried content. |
| Dependency/build changes | [Rust toolchain](../../rust-toolchain.toml) is 1.100.1, web and CI use Node.js 26.14.0, and features [014](../014-node-26-toolchain/spec.md) and [015](../015-rust-image-build-cache/spec.md) changed build inputs and cache stages. Commit `9e6c571` changed locked Rust dependencies. The [production dependency policy](../../backend/deny.toml) currently has an empty advisory ignore list. |
| Existing acceptance paths | [README](../../README.md), [local smoke](../../deploy/scripts/smoke-local.sh), [quickstart filter runner](../../deploy/scripts/verify-quickstart-filters.sh), [CI](../../.github/workflows/ci.yml), [shared image checks](../../.github/workflows/check-image.yml) and [release runbook](../../deploy/ansible/production-image-release.md) supply current entry points. Some historical quickstart prerequisite text and the README Rust version have diverged from active pins. Verify the supported local procedure and correct inaccuracies that affect it if confirmed. |

- **FR-001**: Verification MUST use the final production application image built from an identified current source revision, locked inputs, pinned base and builder images, actual build toolchain, platform and public build parameters. Preserve the default production stage, its four shipped executables, built client, and the distinction from the k6 fixture image.
- **FR-002**: The evidence MUST identify the actual inspected and saved/scanned image by immutable content identity, with the same local image ID in the digest record, vulnerability evidence and running container inspection. Bind secret-scan and image-inventory evidence to that same image. A mutable tag, base-image digest, local image/config ID and registry manifest/index digest have distinct meanings. Record which identity is used and verify relationships when any registry identity is already available. Local verification requires no publication. Demonstrate that a changed tag or mismatched archive cannot cause evidence to be attributed to an unrelated digest.
- **FR-003**: Run the existing final-image vulnerability and repository/image secret scanners and application/dependency SBOM generation required by the current shared image checks. Use the current approved scanner configuration. The existing vulnerability scanner uses dedicated temporary caches and leaves vulnerability database updates enabled. The security scan policy specifies no numeric maximum advisory database age. For final verification, require successful refresh through the existing scanner and dependency advisory tools' normal update/query mechanisms. Record actual scanner/tool identity and version, advisory source, available database version or update metadata, refresh time and outcome, scan time, scope, policy revision, evaluated outcome and redacted evidence. Apply any explicit freshness rule in the effective policy. The production candidate's 24-hour scan validity in the release runbook governs release-candidate expiry. The existing offline secret-only scan retains its separate configuration. Missing tools, unavailable or unconfirmed refreshed advisory data, malformed results, invalid severity fields or unverified image identity must fail verification of the affected check.
- **FR-004**: Apply the machine-readable policy in `deploy/SECURITY_SCAN_POLICY.md`. Current blocking severities are HIGH and CRITICAL after exact reviewed exceptions. UNKNOWN, MEDIUM, LOW and NEGLIGIBLE findings remain visible and are non-blocking under that policy. Secret scanning must pass for both repository and image with zero unexcepted findings of any severity. Preserve fail-closed behavior and secret redaction.
- **FR-005**: Review every current vulnerability exception against actual package inventory and fresh findings, including CVE-2026-107494 and CVE-2026-124709 for `libssl3t64 3.5.9-1~deb13u1`. Establish whether the exact tuple still exists, whether a compatible fix is available, and whether the stated Debian fix status, application binary linkage and QUIC exposure justification still hold. Review against current authoritative advisory information and the shipped executables/runtime behavior. Record evidence and disposition for each entry. Remove obsolete entries when their package/version changes or finding disappears. Retain or introduce only narrow, substantiated, reviewed exceptions permitted by the existing policy and runbook; an unresolved or unsupported justification cannot establish acceptance. Apply the current dependency exception rules as well, including prohibition on unused ignored Rust advisories.
- **FR-006**: Remediate only demonstrated current policy violations or failures of an applicable verification requirement. Prefer compatible changes within the existing pinned runtime, dependency and build architecture. Maintain the existing severity thresholds, secret rules, reviewed-version gates and security regression assertions. A blocked requirement without a suitable correction or valid policy exception must remain visibly blocked.
- **FR-007**: Execute the current `deploy/scripts/dependency-advisories.sh` gate with production lockfiles and the tools specified in CI. Require Rust advisory and license checks (including yanked and unused ignored advisories), reviewed gated-version consistency, production web advisory and license checks, and triage of the full web development-dependency advisory report. A changed gated dependency requires its applicable compatibility evidence to be refreshed.
- **FR-008**: Establish current regression evidence for the same source and dependency inputs. Cover the existing contract regeneration/drift checks, locked Rust formatting, all-feature Clippy and workspace tests, web typecheck/unit/contract tests, and both authoritative quickstart filter modes (`--list` and `--run`, currently 23 filters). Include applicable focused image digest, vulnerability/secret evaluator and scanner, SBOM, dependency policy, packaging, local smoke and CI wiring regression checks, including failure cases for stale/mismatched image evidence. Verify affected dependency compatibility paths such as JWT trust and PostgreSQL migration/role behavior. Use existing suites and entry points, adding focused regression coverage where a demonstrated gap requires it. Execute the required feature checks locally using the existing entry points. Separately, [AGENTS.md](../../AGENTS.md) directs full Rust, web and quickstart CI verification through manual **CI** on the branch under test with `revision`, `source_run` and `source_attempt` blank. Preserve that repository policy and record its CI disposition independently of the local compliance verdict. External CI, including any prerequisite push or publication, requires separate authorization. Where the repository requires external CI acceptance, keep that acceptance pending or blocked until authorized CI evidence exists. Local verification establishes the feature's local compliance verdict. Any repository CI or release qualification remains subject to its governing policy.
- **FR-009**: Verify the final image's exact numeric UID/GID 65532:65532 and actual effective serving-process UID/GID, plus the configuration and successful execution of application-image startup one-shots. Confirm that the normal local runtime uses the scanned image and the existing least-privilege, read-only filesystem, writable temporary mount and runtime-only secret injection configuration from ADR-0006. An unavailable process-identity observation must be recorded as incomplete evidence until verified by a supported observation; do not add shell/debug packages to the shipped image.
- **FR-010**: Verify the supported root README flow (`docker compose build app` and `bash deploy/scripts/smoke-local.sh --up`, followed by its documented stop procedure) in a dedicated disposable local environment. Account for the destructive local-volume reset in `--up`; preserve existing developer/production data. Verify PostgreSQL health, explicit migration and role initialization, catalogue import, startup order, feature seed, `/live`, `/ready`, built client serving and graceful shutdown under the existing lifecycle contract. Use the active pinned versions, including PostgreSQL 19.0 in the current Compose file, and correct demonstrated documentation defects affecting reproduction.
- **FR-011**: Produce a feature-owned verification record with source revision, relevant input hashes, public build context, platform, tool and advisory database provenance, immutable image identity, policy revision, exact reproducible commands, prerequisites, timestamps, exit statuses, summaries and redacted evidence references. Retain the record and supporting evidence with the feature's acceptance history through existing authorized evidence mechanisms. In Temporal execution, artifact references must resolve to available, authorized evidence for the exact tested inputs. Transient images, containers, temporary scanner output, reports and workspace files have no guaranteed lifetime or availability across isolated tasks or attempts. Before running a dependent check, establish availability and identity in its actual execution context. Use an existing authorized artifact/evidence reference or recreate the prerequisite in that context. If a rebuilt image has a different ID, rerun image-specific verification for that ID before claiming compliance. A later rerun must be able to identify the same inputs or explicitly identify differences, including time-dependent advisory updates.
- **FR-012**: For every required check record pass, fail or blocked/unavailable with the reason and evidence. For vulnerabilities record ID, package, installed version, severity, target, exception status, blocking status and disposition. Report unresolved findings, failed prerequisites, remediation results and outstanding decisions explicitly, even where a finding is non-blocking. A local compliance pass requires affirmative current evidence for every required local check. Apply the existing Temporal single-task authority rules in [the testing policy](../../.agent/policies/testing.md) and [the implementation policy](../../.agent/policies/implementation.md). The assigned executor acts within one trusted frozen task. The validator selects and runs required gates and its report supplies authoritative command evidence. Executor-run commands are descriptive evidence. Explicitly authorized reuse of durable evidence requires an input match. Missing permissions or prerequisites for a required check must be recorded as blocked, with unexecuted commands recorded as `not_run` in the applicable report. Resume verification only through the existing authorized validation path or other already authorized repository mechanism. The executor stops at the assigned task boundary, including on blockage.
- **FR-013**: Keep current and historical evidence distinguishable. A changed artifact, tested source/lockfile, relevant policy, tool configuration or stale advisory input invalidates the associated earlier result as proof of current compliance. Rebuild and reverify affected results after remediation; preserve unaffected evidence only with a verified input match and recorded rationale. Failed or interrupted attempts must never promote leftover evidence as current.
- **FR-014**: Preserve all historical feature 009 specification, plan, tasks, completion baseline and verification artifacts, and previously accepted evidence under shared tracked artifact paths. Use independent feature-owned evidence and verification inputs. Preserve the existing prebuilt-candidate and digest-based deployment contracts. Verification is local, at normal CPU speed, using existing infrastructure and synthetic credentials. Production access, publication, deployment, external configuration changes, broad upgrades and infrastructure redesign are outside this feature's scope.

### Key Entities *(include when the feature involves data)*

- **Verified application image**: Final application artifact identified by its immutable local image/config ID and platform, associated with the source and build inputs that produced it.
- **Verification attempt**: An execution against identified inputs, with timestamps, commands, outcomes and evidence references. A subsequent attempt may supersede its compliance claim while preserving its history.
- **Security finding and exception**: Scanner-reported vulnerability or secret finding evaluated under the identified active policy. A vulnerability exception is scoped by exact vulnerability ID, package and installed version, with reviewed supporting rationale.
- **Verification record**: Feature-owned report linking the selected candidate and all applicable checks, current disposition, unresolved items and reproducibility information.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: N/A. Verification concerns delivery artifacts and existing behavior. No canonical learning domain concept or ownership changes.

**Invariants**:

- **DM-001**: Existing domain and security invariants remain satisfied by current regression evidence. Verification has no authority to change learning rules or weaken security assertions.
- **DM-002**: N/A for new domain transitions. No rule version, canonical inputs or server-time interpretation changes.

**Learning Subject Impact**: N/A. No word, expression or grammar-pattern changes.

**LearningUnit Readiness**: N/A. Existing Meaning and LanguageSet rules are preserved.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
| --- | --- | --- | --- | --- | --- |
| FM-001 | Build unavailable, missing permission or prerequisite, missing cross-workspace artifact, mutated tag or digest mismatch | Reject the affected verification attempt; record unavailable required checks as blocked | Preserve historical evidence and verify identity before reuse | Resolve the prerequisite through an existing authorized mechanism or rebuild and repeat affected checks on an identified image | Blocked or failed result with cause |
| FM-002 | Scanner/advisory source unavailable, refresh cannot be established, malformed output or stale evidence | Fail closed for the affected check | Preserve last valid evidence as historical | Retry through existing authorized update/query mechanisms or isolate output; report blocked if unavailable | No current compliance pass |
| FM-003 | Blocking finding or invalid exception | Evaluate exact policy and record the finding | Preserve all findings and exception rationale | Apply compatible remediation or a valid reviewed exception where allowed and rescan; otherwise remain blocked | Explicit blocking finding and disposition |
| FM-004 | Advisory, license, regression or quickstart filter failure | Fail the owning check | Preserve locks and existing acceptance assertions until a reviewed correction | Rerun after focused correction; retain failure otherwise | Identified failing check and outstanding work |
| FM-005 | Unsafe local volume, wrong image, root runtime, failed startup, unhealthy probe or unsuccessful stop | Stop acceptance and avoid destructive actions against existing data | Preserve existing local/production data; use disposable fixtures | Isolate the environment or fix the demonstrated cause and rerun the affected lifecycle checks | Failed or blocked smoke verification |
| FM-006 | Remediation changes an evidence input, a check is interrupted or an earlier task's evidence cannot be accessed or matched | Invalidate the affected current result | Preserve previous attempt and redacted findings | Repeat affected checks on final inputs or use explicitly authorized, matching durable evidence; record any blocked reruns | Current evidence matrix reflects incompleteness |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: Existing HTTP API, web client, semantic screen documents and mobile consumers are affected through compatibility risk from rebuilding the application.

**Canonical Contract Sources**: Existing TypeSpec projects under `specs/001-language-profile-onboarding/contracts` and `specs/004-registration-account-policy/contracts` remain authoritative. No new wire contract is introduced.

**Schema and Consumer Versions**: Preserve the currently accepted API and schema versions, existing clients' supported capability windows and semantic fallbacks. Preserve existing image entrypoints, build arguments, Compose runtime requirements, health endpoints and immutable digest promotion interfaces.

**Breaking Change Policy**: N/A for new interfaces; breaking changes are outside scope. Confirm compatibility through the existing contract and regression gates.

**Generated Artifacts**: Regenerate through the current pinned verification entry point and require zero unexplained drift. Generated schemas remain derived from canonical sources.

**Backend Ownership**: No change to screen composition, eligibility, flags, experiment assignment or allowlisted actions.

**Client Ownership**: No change to native interaction, layout, accessibility, navigation, permission or media ownership.

**Screen Contract Restrictions**: Existing semantic allowlists and executable-content restrictions remain in force.

**Client Capabilities and Fallbacks**: Existing unknown optional component and required supported fallback rules remain in force. FR-008 covers compatibility checks.

## Offline Behavior *(mandatory)*

**Available Offline**: N/A for new journeys. Existing offline journeys remain covered by current regression suites; advisory retrieval requires access to its existing sources.

**Operation Identity and Idempotency**: No change to stable operation IDs or mutation retry semantics.

**Synchronization and Conflicts**: No change to ordering, detection, resolution or recovery.

**Cache and Expiration**: No change to client cache scopes, expiration or pending-action handling. Verification must identify any build cache inputs affecting the selected image and ensure the artifact matches its recorded inputs.

**Time Source**: No change to canonical server time or client offset. Verification records UTC execution and advisory-data timestamps.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: Maintainers and authorized local verification runners may build, inspect, test and record local artifacts. Application access control, owner checks and runtime roles remain subject to the existing security policies. Production credentials and access are outside scope. Runtime least privilege and no test-only fixture binary in the final stage are acceptance requirements (FR-001, FR-009).

**Ownership and Input Validation**: Reports must be validated against the existing scanner/evaluator schema and policy, including valid digests, severity and exact exception fields. Existing auth, input validation and ownership controls remain covered by regression checks. Treat scanner findings and advisory content as external data.

**Abuse Controls**: Existing rate-limit and security audit behavior remain covered by quickstart/regression checks. Record verification actions, digest association, exception decisions and findings in the feature evidence. Blocking findings, identity mismatch or missing mandatory checks trigger a failed/blocked verdict; no new application alerts or rate limits are required.

**Data Rights**: No learner data is required. Use disposable synthetic local inputs and redact secret values, raw advisory bodies, image environment and sensitive payloads according to the security scan policy. Retain the non-personal redacted verification record with feature acceptance history. Application export, deletion and retention behavior remain governed by existing contracts.

**Child, Parent, and Teacher Access**: N/A. No access or consent model changes and no child data used.

**Separate Child Threat and Privacy Analyses**: N/A. No change to child data, voice, generated content, parental or teacher access, or consent records.

**Voice and Generated Content**: N/A. No recording, moderation or generated content changes.

**AI Prompt Data**: N/A. Verification needs no application AI operations or prompt data.

## Observability Requirements *(mandatory)*

**Structured Logs**: Existing redacted verification outputs and evidence must correlate with the attempt, source revision and image ID. Include actual timestamps, tool and policy identity, command disposition and failure reason (FR-011–FR-013).

**Metrics**: Record check counts by outcome and vulnerability counts by severity and exception/blocking status. Zero unresolved blocking findings and zero missing mandatory check results are the acceptance thresholds. No new production metric labels or alert infrastructure.

**Distributed Traces**: N/A for verification-specific traces. Existing production request/job tracing remains governed by the current configuration.

**Required Outcomes**: Capture verification completion, failed prerequisites, retries, startup/health/shutdown results and unresolved findings. Existing application request, job, AI, media, experiment, synchronization and review signals remain unchanged. There is no new application workload or performance target; smoke checks use their existing operational windows.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A. No application AI capability is exercised or introduced.

**AI Stages and Schemas**: N/A. No generation, validation or judging changes.

**Canonical Data Boundary**: No AI-generated output is written to canonical domain data.

**Pre-Judge Checks**: N/A. There is no AI judge.

**Evaluation Gate**: N/A. No AI acceptance rule changes.

**Operation Records**: N/A. No application AI calls.

**Provider Replacement**: N/A. No provider changes.

**Paid-Operation Attribution**: N/A for new paid application operations. Local verification uses existing build and test resources.

**Cost Budget**: Zero new paid infrastructure, media or application AI operations during this feature. Existing local verification uses normal CPU speed; no new performance or capacity claim is in scope.

## Experiment Impact *(mandatory)*

**Feature Flags**: N/A. No flag introduced or changed.

**Experiment**: N/A. No new experiment or altered population.

**Assignment and Exposure**: Existing deterministic assignments and render-time exposure rules are preserved.

**Child Safety Review**: N/A. No experiment involving children.

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: Web runtime packaging and backend compatibility are in scope. Android and iOS maintain their current shared contracts; no native implementation changes.

**Accessibility**: No interaction or accessibility change is intended. Existing web regression checks cover supported behavior and the verified image serves the built client.

**Language and Locale**: No language identifiers, scripts, direction, normalization, pluralization, pronunciation or formatting rules change.

**Native Behavior**: No native platform feature changes; preserve existing platform-specific ownership and compatible shared contracts.

**Acceptance and Test Links**: AC-US2-002 and AC-US3-002 cover web/contract and runtime regression risks. Platform-specific accessibility and locale requalification is N/A unless remediation demonstrates an affected behavior requiring focused checks.

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
| --- | --- | --- | --- |
| FR-001–FR-003, AC-US1-001, FM-001–FM-002 | Image build, identity and negative regression | Actual production stage; existing digest/scan/SBOM tests; changed tag, mismatched image/archive and unusable output cases | Actual inspected ID, matched scan and inventory evidence, failures rejected |
| FR-003–FR-006, AC-US1-002–003, FM-002–FM-003 | Security scan and review | Current policy, refreshed advisory data, exact exception tuples and documented advisory/linkage/exposure evidence; severity and secret evaluator tests | Recorded refresh provenance, policy pass, complete findings and exception dispositions; unavailable refresh and malformed or disallowed cases rejected |
| FR-007, AC-US2-001, FM-004 | Dependency policy and focused compatibility | Actual pinned Cargo and web lockfiles, reviewed-version records, current audit tools and advisory/license policy; relevant JWT/database/schema/Firebase checks | Current audit, license, reviewed-version and compatibility results |
| FR-008, DM-001, AC-US2-002, FM-004 | Contract, unit, integration, consumer and quickstart regression | Local entry points for the current CI suite, both contract projects, locked Rust workspace, web regression, authoritative filter list, existing deployment verification and CI wiring tests | Successful local checks, zero unexplained drift, all filters discovered and executed correctly; separate disposition of repository-required external CI |
| FR-009–FR-010, AC-US3-001–002, FM-005 | Local end-to-end and lifecycle smoke | Disposable local Compose, inspected final image, synthetic credentials, supported startup and stop; existing smoke, packaging and lifecycle tests | Image/config/process identities, read-only settings, ordered one-shot completion, healthy endpoints, served assets and shutdown evidence |
| FR-011–FR-014, AC-US4-001–002, FM-001, FM-006 | Evidence review and negative regression | Current and superseded attempts, source/input/policy identities, interrupted run, unavailable cross-task prerequisites and existing historical artifacts | Complete current requirement-to-result mapping, authoritative validator evidence or explicitly authorized matching evidence, blocked unavailable checks, historical artifacts preserved |

**Omitted Test Types**: New domain property tests, migration redesign, backup/restore rehearsals, external production/staging tests, independent load benchmarks, AI evaluations and experiment A/A tests do not reduce the stated verification risks beyond the existing regression coverage for unchanged behavior. Existing quickstart suites retain their domain, database, contract, offline, failure and security tests. New platform accessibility/localization suites are unnecessary for unchanged client interfaces; focused checks apply if evidence identifies an affected behavior.

## Migration Requirements *(mandatory)*

**Data and Content**: N/A for new schema or content migration. Verify existing explicit migration and catalogue procedures against a disposable database.

**Contracts and Clients**: No new versions, overlap period or client migration. Existing compatibility contract applies.

**Deployment**: Verify local image identity and the existing ordered startup/stop flow. Preserve digest-based prebuilt promotion, existing rollback policy and production migration ordering in the release runbook. If remediation breaks a candidate, restore or replace affected inputs locally and reverify. No production rollout forms part of acceptance.

**Required Migration Tests**: Existing migration and role compatibility tests and local one-shot startup must pass. No new forward/rollback migration is introduced.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: For the final verification attempt, 100% of image-specific evidence is traceable to the one explicitly identified final application image, including the running local artifact.
- **SC-002**: At the recorded verification time, zero unexcepted HIGH/CRITICAL vulnerabilities, zero unexcepted secret findings, zero blocking dependency violations and zero invalid retained vulnerability exceptions are present for a compliant verdict.
- **SC-003**: All required regression checks and quickstart filters pass for the final applicable inputs; one complete isolated local startup and stop succeeds with the required non-root UID/GID, ordered initialization and both health probes within the existing operational windows.
- **SC-004**: Every mandatory check and every finding has a documented evidence reference and disposition. Zero unresolved blocking or incomplete mandatory checks are represented as successful compliance. The maintainer can repeat the procedure using the recorded inputs.
- **SC-005**: Historical feature 009 artifacts, tasks and completion baseline retain identical bytes, and the feature introduces zero new infrastructure or unauthorized production operations.

## Assumptions

- The maintainer is the primary beneficiary. Verification targets the current final application image for local development and the existing production artifact shape, with the actual platform recorded. It does not establish a certification of production configuration or an already deployed digest.
- The repository's current security policy, production dependency policy, Constitution IX, XI and XII, [ADR-0006](../001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md), and current CI/runbook entry points establish applicable acceptance rules. The historical quickstart and feature 009 results provide context; active pins and current executable checks govern reproducibility.
- The local build, scanner, advisory feeds, test tools, disposable Compose environment and required permissions are prerequisites to verify in the assigned execution context. Availability across isolated Temporal task workspaces is unproven until checked. The existing trusted workspace preflight checks Docker for Docker-backed gates and checks offline Rust lockfile resolution where applicable. Use that preflight and the existing validator authority. Unavailability has the disposition in FM-001 or FM-002.
- Current vulnerability presence, availability of fixes, validity of exceptions and successful runtime behavior remain to be established during feature execution. No new security finding or current passing scan is asserted by this specification.
- New implementation work, if needed, will be planned independently from historical feature tasks and limited to demonstrated verification or policy failures. Any actual release, publication or external CI action requires the repository's applicable authorization.
