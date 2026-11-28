# Implementation Plan for CI repair

**Branch** `009-ci-repair` · **Baseline** `a619473` · **Specification** [spec.md](spec.md)

## Summary

Repair the four reported CI problems in small, independently verified changes. Use the existing audit policy, quickstart filter rules, and container delivery process. Recheck the complete dependency and image gates after the targeted changes land.

## Technical Context

Rust 1.97.1 with Cargo features and a locked workspace. Existing validation uses Cargo, RustSec, cargo-deny, Bash, Docker Compose, and Trivy. Node.js 24.18.0 supplies the existing TypeSpec and Vite checks. No runtime service, storage, or contract is added. Keep the container's non-root user, image digest pin, lifecycle behavior, and rollback path. Product domain, accessibility, offline behavior, experiments, and AI features remain outside the requested changes.

## Constitution Check

| Principle | Status | Evidence |
| --- | --- | --- |
| I. Domain model | N/A because domain rules and data are unaffected | [Domain model](spec.md#domain-model-impact) |
| II. TypeSpec | Pass, existing contracts remain authoritative | [Compatibility](spec.md#contract-and-compatibility-impact) |
| III. Backend-driven UI | N/A because screen data and clients are unaffected | [Compatibility](spec.md#contract-and-compatibility-impact) |
| IV. Experiments | N/A because assignment and exposure stay unchanged | [Experiment impact](spec.md#experiment-impact) |
| V. Modules | Pass, feature gating stays inside identity_access | [Compatibility](spec.md#contract-and-compatibility-impact) |
| VI. Learning core | N/A because scheduling and history are unaffected | [Domain model](spec.md#domain-model-impact) |
| VII. AI dependency | N/A because no application AI operation changes | [AI and cost](spec.md#ai-and-infrastructure-cost-impact) |
| VIII. Offline and idempotency | N/A because offline flows and time rules are unaffected | [Offline behavior](spec.md#offline-behavior) |
| IX. Security and child safety | Pass, dependency and scan policies stay enforced | [Security](spec.md#security-privacy-and-child-safety) |
| X. Observability and cost | Pass, existing validation evidence suffices | [Observability](spec.md#observability-requirements) |
| XI. Risk-based testing | Pass, checks cover each reported failure and compatibility risk | [Test strategy](spec.md#test-strategy) |
| XII. Container delivery | Pass, local non-root artifact verified by digest | [Migration and delivery](spec.md#migration-requirements) |
| XIII. Accessibility and localization | N/A because product interfaces are unaffected | [Platform impact](spec.md#accessibility-and-localization) |
| XIV. Simplicity and ADRs | Pass, existing infrastructure and policies are reused | [Research](research.md) |

The gates apply to the completed design. A dependency provider or runtime platform change that triggers an ADR requires the relevant review before acceptance.

## Project Structure

- `backend/crates/identity_access/src/` contains the conditional code and test support.
- `backend/Cargo.toml`, `backend/Cargo.lock`, `backend/dependency-probes/`, and `artifacts/rollout/` contain gated Rust dependency evidence.
- `deploy/scripts/verify-quickstart-filters.sh`, the affected Rust tests, and `.github/workflows/ci.yml` contain the quickstart selectors.
- `deploy/Containerfile` pins the runtime image. Existing delivery scripts build, identify, and scan the artifact.
- This feature needs no schema, data model, or external contract artifact.

## Execution

Do independent warning and quickstart work first. Update compatible Rust transitive dependencies before the two parent chains, which share the lockfile. Verify the final application image after the dependency repairs. Keep a task paused if a required supported upstream fix is unavailable. Follow the exact validation sequence in [quickstart.md](quickstart.md).
