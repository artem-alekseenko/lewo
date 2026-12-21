# Planned verification procedure

Feature 016 | [Specification](spec.md) | [Plan](plan.md) | [Evidence model](data-model.md) | [Research](research.md)

This guide describes the future authorized verification procedure and expected evidence. It assumes the identified verification gaps have been corrected. Planning does not execute this procedure. Use the current repo scripts and exact applicable task/validator authority; the commands below are local operator commands, not a Temporal command declaration.

## 1. Establish prerequisites and evidence context

Start from the identified source and policy in a dedicated authorized local checkout. Record revision, scoped source changes if any, lockfile hashes, Containerfile pins, actual tool versions and public build context. Use the product Node 26.14.0 installation, Rust 1.100.1 with rustfmt/clippy, cargo-audit 0.22.2 and cargo-deny 0.20.2 as currently pinned by CI, Python 3, Docker/Compose and ELF tooling. Use the pinned Trivy/Syft fallback containers if approved local binaries are absent. Verify network access to required existing sources and enough disk space for build/test output, Docker-save archives and database fixtures. Use normal CPU speed.

Read-only prerequisite examples:

```bash
git rev-parse HEAD
git status --short
rustc --version
cargo audit --version
cargo deny --version
node --version
npm --version
python3 --version
docker compose version
docker info --format '{{.ServerVersion}}'
```

Authorize the required execution context before actual checks. At planning time the Docker daemon probe in the authoring shell was denied. The trusted validator preflight checks Docker and relevant offline Cargo resolution for supported gates. For other checks use the existing authorized local path described in [research R3](research.md#r3--execution-prerequisites-and-authority-fr-008fr-014). Do not assume a prior workspace's image or files exist. Capture output and statuses in the existing evidence mechanism with a feature-owned verification record. Keep historical tracked artifacts intact by executing in an authorized disposable checkout, collecting only newly generated redacted outputs and preserving the original tracked bytes. Before use of smoke --up, verify that the explicitly named local postgres volume, project and port 8080 are disposable/available in that actual Docker context. The procedure resets the volume; an existing Git-worktree boundary does not isolate the daemon. Use synthetic local configuration and no production inputs.

## 2. Dependency pre-check and focused regression

Run the existing policy gate on the selected revision before expensive final image verification:

```bash
bash deploy/scripts/dependency-advisories.sh
```

Capture current advisory refresh/query evidence and exit statuses. Require its actual policy evaluation to pass, including gated version and license checks. Triage full dev npm report. Resolve only current demonstrated violations, with focused owning compatibility checks if pins change. Exercise the changed deployment verification paths using the existing suites:

```bash
python3 -m unittest deploy.scripts.test_record_image_digest
python3 -m unittest deploy.scripts.test_image_vuln_scan
python3 -m unittest deploy.scripts.test_secret_scan
python3 -m unittest deploy.scripts.test_generate_sbom
python3 -m unittest deploy.scripts.test_dependency_advisories
python3 -m unittest deploy.scripts.test_ci_image_vuln_scan_wiring
python3 -m unittest deploy.scripts.test_ci_secret_scan_wiring
python3 -m unittest deploy.scripts.test_ci_sbom_wiring
python3 -m unittest deploy.scripts.test_ci_advisory_wiring
python3 -m unittest deploy.scripts.test_ci_quickstart_filter_wiring
python3 -m unittest deploy.scripts.test_publish_production_image
python3 -m unittest deploy.scripts.test_account_policy_packaging
python3 -m unittest deploy.scripts.test_compose_build_app
python3 -m unittest deploy.scripts.test_smoke_local
```

Execute focused tests for the shared archive identity check through the owning wrapper suites. Required regression outcomes include retargeted tag or wrong archived config rejection, no stale report promoted, exact policy behavior, unchanged publication contract and redacted errors. Keep any prior failures recorded.

## 3. Build and verify the selected image

Use the supported root Compose build from final application inputs and existing local public Firebase defaults or explicitly documented synthetic values. Use default production stage and actual linux/amd64 platform as in current CI (record platform). Build once per changed build input set. In the same authorized environment:

```bash
docker compose build app
bash deploy/scripts/record-image-digest.sh
```

Read the newly produced digest only after successful recording and compare against Docker inspect of the current local tag and immutable ID. Export full validated ID as `LEWO_APP_IMAGE` to all existing scan calls in this session, with the shared script identity correction in place. Verify user/config by ID; image ID and Config.User may be printed separately, never full inspect JSON or Config.Env. Use a fresh output context so old tracked reports cannot be treated as current.

```bash
export LEWO_APP_IMAGE="$(cat artifacts/security/image-digest.txt)"
docker image inspect --format '{{.Id}} {{.Config.User}} {{.Os}}/{{.Architecture}}' "$LEWO_APP_IMAGE"
bash deploy/scripts/image-vuln-scan.sh
```

Capture actual vulnerability scanner/advisory DB provenance, the newly generated redacted report and status even for policy-blocking findings. Review both existing OpenSSL exception tuples against current inventory/findings, Debian advisory information and shipped executable linkage/protocol exposure. Existing exact policy controls acceptance. If policy-only correction is justified and image inputs are unchanged, keep the same inspected ID and re-evaluate with a final refreshed scan under final policy. If the actual base/dependency/build inputs change, rebuild and record the resulting ID. Complete final scans and inventory on that ID:

```bash
bash deploy/scripts/secret-scan.sh
bash deploy/scripts/generate-sbom.sh
sha256sum artifacts/security/image-vuln-scan/image.json
sha256sum artifacts/security/secret-scan/repository.json artifacts/security/secret-scan/image.json
sha256sum artifacts/security/sbom/application-image.cdx.json artifacts/security/sbom/backend-cargo.cdx.json artifacts/security/sbom/web-npm.cdx.json
```

Only hash and retain files that were produced by their specific checked invocation. Independently execute required checks even when another check fails if safe in that context; keep successful unrelated evidence and all actual findings. Expect usable reports, current provenance, zero blocking vulnerabilities and secret findings after policy evaluation, and valid SBOMs for the verified ID and the recorded lockfiles. No raw scanner output or secret values in evidence. If a changed tag, archive mismatch, missing current report or unconfirmed update is observed, mark the affected check failed or blocked.

## 4. Local startup and stop of the same final image

Follow [README local run](../../README.md) and the existing smoke script; confirm disposable volume/context and that the Compose tag still resolves to the inspected ID before startup. Do not launch a second build during smoke.

```bash
bash deploy/scripts/smoke-local.sh --up
```

Use the smoke script's normal windows (90s HTTP probe, 120s one-shot checks unless documented overrides are used). Record actual local PostgreSQL health; successful migrate, login-roles and catalogue-import ordering and seed; application /live and /ready health. For app and application-image startup one-shots inspect only targeted fields for image ID, Config.User, HostConfig.ReadonlyRootfs, relevant mount configuration, exit codes and times. Require exact matching image ID and 65532:65532 for app and application-image one-shots. Confirm the serving process's effective UID and GID via authorized host process observation or Docker top with numeric effective identifiers; missing proof is incomplete even if the smoke script passes. Check root HTTP response and at least one referenced hashed client asset via the same local origin. Use the existing stop commands on the known disposable project, record app exit and graceful shutdown evidence (see lifecycle tests), and verify the expected stopped state. No force kill to manufacture success. Preserve unrelated containers, volumes and data; keep only redacted evidence.

## 5. Final source regression gates

On final applicable source inputs, use current CI toolchain and exact suite entry points. Install web dependencies from the committed lockfile if required by the test context.

```bash
bash scripts/contracts/verify-generated.sh
cargo fmt --manifest-path backend/Cargo.toml --all -- --check
cargo clippy --locked --manifest-path backend/Cargo.toml --workspace --all-targets --all-features -- -D warnings
npm ci --prefix web
cargo test --locked --manifest-path backend/Cargo.toml --workspace --all-features
npm run typecheck --prefix web
npm run test:unit --prefix web
npm run test:contract --prefix web
bash deploy/scripts/verify-quickstart-filters.sh --list
bash deploy/scripts/verify-quickstart-filters.sh --run
```

Also run the existing named contract, architecture and focused account-policy commands from `contracts-rust-web` in [CI](../../.github/workflows/ci.yml), and applicable dependency-specific compatibility tests when gated versions change. Preserve existing checks even when an overlapping broad suite ran. Current authoritative filters number 23; discover all, verify selection and execute with no unexpected overlap. Keep the toolchain and target cache for this authorized session where safe. Use validator report for supported orchestrated gates; report unsupported/unavailable required gates explicitly and use the separately authorized direct verification procedure. A final full suite is scheduled only after demonstrated failures have been remediated, with affected reruns for any subsequent source change.

## 6. Acceptance record

Write feature-owned verification evidence described in [data-model.md](data-model.md), including every mandatory check, source/input and image identity, policy/tool/advisory context, commands, outcomes, evidence paths/hashes and all findings/exception decisions. Record final local verdict with unresolved findings, failed and blocked checks explicit. For the authoritative repository manual CI full-suite acceptance, record disposition independently; when separately authorized use manual CI on the branch under test with all recovery inputs blank as required by AGENTS.md. External CI evidence does not substitute for same-image local checks. Production release qualification follows the current prebuilt-candidate runbook and is outside this local verification feature. No push, publication or deployment is implied.
