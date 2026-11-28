# Feature Specification: CI repair

**Branch**: `009-ci-repair` · **Baseline**: GitHub Actions run `46128979788` at `a619473` · **Status**: Ready for implementation

## User Scenarios & Testing

### US1 — Clean identity builds (P1)

The maintainer runs the focused account-policy checks and the full Rust checks. Both feature configurations compile without the 12 `identity_access` warnings from the baseline, and existing integration test helpers still compile in the configurations that use them.

### US2 — Rust dependency checks pass (P1)

The maintainer runs the existing dependency policy checks. The lockfile resolves past the reported affected versions or removes the affected copies through a supported feature or parent change. Existing auth and database tests verify compatibility after parent updates.

### US3 — Quickstart suites are discoverable (P1)

The maintainer runs quickstart discovery and the filtered suites. Each intended test is still discoverable with its designated leaf prefix, and unrelated tests still run in their owning suites. No qualified-name collisions remain.

### US4 — Local application image passes its scan (P1)

The maintainer builds the application image locally, records its immutable digest, and scans it. The seven unexcepted Debian package findings in the baseline are absent. The image keeps its existing non-root user, application binaries, and startup behavior.

## Requirements

- **FR-001**: Align declarations and imports with the feature configurations that use them. Preserve feature behavior and test assertions.
- **FR-002**: Resolve the blocking RustSec reports in the current lockfile and preserve the existing advisory and license policy. Remove an existing exception only when verification demonstrates it is obsolete.
- **FR-003**: Resolve `auth_`, `identity_`, and `owner_export_` collisions with preservation of coverage and acceptance of both quickstart modes.
- **FR-004**: Resolve the seven image findings affecting `libssl3`, `libc6`, `ca-certificates`, and `tzdata` through a reviewed, pinned image update. Rebuild and verify the final application image by digest.

## Domain Model Impact

No changes to domain rules, inputs, data ownership, state transitions, or persisted entities. Auth and database compatibility checks cover the effects of dependency changes on existing behavior.

## Failure Modes

An unavailable compatible dependency or patched image blocks the affected task. Record the range, origin, and failed check for the maintainer. Existing audit and scan failures remain blocking until the artifact passes policy. A failed build or check leaves production and application data untouched.

## Contract and Compatibility Impact

The existing TypeSpec and wire contracts stay authoritative. Preserve JWT verification, PostgreSQL migration and access behavior, test coverage, application startup, and non-root image execution.

## Offline Behavior

No change to operation identities, sync, caching, time sources, or offline journeys. Dependency retrieval and advisory refresh use the existing online verification path.

## Security, Privacy, and Child Safety

Preserve security checks and the scope of accepted exceptions. Validate with inventories, audit output, and existing regression tests. No production, user-data, consent, voice, secrets, or child-access changes.

## Observability Requirements

Existing CI logs and scan results supply evidence. Record commands, results, and the tested image digest for the maintainer. No application signal changes.

## AI and Infrastructure Cost Impact

No application AI operation, paid feature, or infrastructure change. Use the existing development orchestrator, local build, and CI gates for verification.

## Experiment Impact

No changes to flags, assignments, exposures, or experiment populations.

## Accessibility and Localization

No UI, interaction, locale, or platform changes. The existing web, Android, and iOS interfaces retain their contracts.

## Test Strategy

| Risk or requirement | Required evidence |
| --- | --- |
| FR-001, conditional compilation | Targeted account-policy build and all-feature Clippy |
| FR-002, dependency and compatibility | Lockfile advisory and license checks, JWT trust checks, PostgreSQL migration check |
| FR-003, accidental loss or selection of tests | Quickstart discovery and execution, owning tests with their renamed selectors |
| FR-004, image security and runtime compatibility | Local image build, immutable digest, final-image scan, local smoke check |

## Migration Requirements

No schema, content, or client migration. Use the existing local container build and validation flow. Restore earlier dependency and image pins if a candidate fails its compatibility tests. Publication and deployment require separate authorization.

## Success Criteria

- **SC-001**: Zero baseline warnings in the affected builds.
- **SC-002**: Zero blocking advisory or license findings under the current policy.
- **SC-003**: Zero unexpected filter matches, with every quickstart suite executing successfully.
- **SC-004**: Zero unexcepted findings in the rebuilt image, with non-root startup verified locally.

## Assumptions

The scope is the four reported CI problems. External registries and advisory databases can change, so validate resolved versions against a freshly fetched report. The campaign only builds and checks local artifacts.
