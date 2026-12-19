# Feature 016 verification record

Verdict: **PASS** (local verification). External CI and production release
qualification are outside this feature and were not run.

Executed by direct local execution, as the owner authorized for this feature only.
All checks below ran on 2026-12-19 (UTC).

## Identity

| Item | Value |
|---|---|
| Source revision | `39559a2fd9a24c00f9c2a1541971cadbe69b9c67` (branch `016-runtime-image-security-verification`) |
| Verified image ID | `sha256:5c5b2ae7b802a4eec26cbca9343c488752d7f407d4c0fda87723440ab5a0161e` (OCI index digest, containerd image store) |
| Local tag | `lewo-language-profile-onboarding:verify-016-f13bb571-step4` |
| Platform / user | linux/amd64, `65532:65532` |
| `backend/Cargo.lock` | `sha256:b7dbcf46bca5c22f167faf52b5e1cc561bca0e074f3ed1cc12f6db8c1da8e806` |
| `web/package-lock.json` | `sha256:8052fb66b9bb297bfd4f321dea1f3dcf64ec1948cc4954dc01a79b511a1d79bd` |
| Toolchains | Rust 1.100.1, Node 26.14.0, cargo-audit 0.22.2, cargo-deny 0.20.2, Trivy 0.76.2, Syft 1.57.2 (pinned images) |

The image was built from `f13bb57`. The later commits `cd64992` and `39559a2`
change only `deploy/scripts/` verification code, its tests and
`deploy/SECURITY_SCAN_POLICY.md`, so the image build inputs are unchanged and the
image was not rebuilt.

## Corrections made by this feature

| Commit | Change |
|---|---|
| `f13bb57` | Resolve the image tag once to an immutable ID; export, scan and record that ID; reject a mismatched archive before any scanner runs |
| `cd64992` | Verify OCI archive identity (index → platform manifest → config → ordered layers, cross-checked with `manifest.json`); legacy config-digest archives keep their check |
| `39559a2` | Remove the obsolete exceptions CVE-2026-107494 and CVE-2026-124709. They were pinned to libssl3t64 3.5.9-1~deb13u1; the image ships 3.5.10-1~deb13u1, which fixes both (DSA-6682-1) |

No dependency, lockfile, base image or Containerfile change was needed.

## Results

| Check | Result |
|---|---|
| Dependency gate `dependency-advisories.sh` (Step 3, revision `f13bb57`, same lockfiles) | PASS: no blocking findings |
| Real `docker save` archive vs `verify-image-archive.py` | PASS; a wrong expected ID is rejected |
| `image-vuln-scan.sh` (Trivy DB refreshed 09:00:49Z from `mirror.gcr.io/aquasec/trivy-db:2`) | PASS: 0 CRITICAL/HIGH, 0 allowlisted, 41 below threshold |
| `secret-scan.sh` (repository and image) | PASS: 0 remaining; 1 allowlisted test fixture key |
| `generate-sbom.sh` (image, Cargo, npm) | PASS |
| Runtime smoke (`smoke-local.sh`, isolated project) | PASS |
| Final regression (below) | PASS |

### Image vulnerabilities below threshold (Debian 13.8 base packages)

| Package | Installed | Findings |
|---|---|---|
| gcc-14-base, libgcc-s1, libgomp1, libstdc++6 | 14.2.0-19 | 7 each (6 MEDIUM, 1 LOW) |
| libc6 | 2.41-12+deb13u6 | 11 (4 MEDIUM, 7 LOW) |
| libssl3t64 | 3.5.10-1~deb13u1 | 2 (1 MEDIUM, 1 LOW) |

None of them fails policy. They come from the pinned distroless base and are
fixed by a future base image update, not by this feature.

### Non-blocking dependency findings (Step 3)

| Finding | Disposition |
|---|---|
| RUSTSEC-2026-0440 astral-tokio-tar 0.6.4 (unmaintained, test-only via testcontainers) | Kept, no patched release |
| RUSTSEC-2026-0543 chrono 0.4.45 (unmaintained) | Kept, no patched release |
| GHSA-3924-r96c-gp9w minimatch 11.0.9 (LOW, dev-only) | Kept; 11.0.10 is a possible follow-up lockfile refresh |

### Runtime

The stack ran as Compose project `lewo-016-verify` with a temporary override.
The override set the app, migrate and catalogue-import images to the verified
tag and gave the database volume its own name, `lewo-016-verify_postgres-data`.
Results:

- migrate → catalogue-import → app ordering; the onboarding seed migration 3004 and its feature row are present.
- All three application containers ran image `sha256:5c5b2ae7…`, `User=65532:65532`, `ReadonlyRootfs=true`. migrate and catalogue-import exited with 0.
- `docker top` shows `api_runtime` running with UID/EUID/GID/EGID 65532.
- `/live` and `/ready` are healthy. `GET /` returns 200 HTML, and the referenced hashed asset `/assets/index-*.js` returns 200.
- `docker compose stop app`: exit 0 after about 1 s, `process.graceful_shutdown` logged, no OOM kill.
- Afterwards only that project's containers, network and volume were removed. The developer project, its volume and the `:local` tag were not touched.

### Final regression at `39559a2`

The same commands as the CI `contracts-rust-web` job, plus the quickstart filters and deployment script tests:

| Step | Result |
|---|---|
| `scripts/contracts/verify-generated.sh`, `cargo fmt --check`, `cargo clippy --all-targets --all-features -D warnings` | PASS |
| Rust contract, architecture and account-policy filtered tests | PASS |
| `cargo test --locked --workspace --all-features` | PASS: 1895 passed, 0 failed |
| Web typecheck; unit tests 707/707; contract tests 122/122 | PASS |
| `verify-quickstart-filters.sh --list` / `--run` | PASS: 23 filters, 654 tests passed |
| `deploy/scripts` unittest discovery | PASS: 298 tests |

## Evidence

The scanner runs used a disposable worktree at `39559a2`, so the tracked
historical `artifacts/security/` files were not overwritten. Redacted copies:

| File | SHA-256 |
|---|---|
| [evidence/image-vuln-scan.json](evidence/image-vuln-scan.json) | `4c5879b33a5709f7a64ad4b7753d6eef02eb39de6846aca0fa01ba66d3cc6d07` |
| [evidence/secret-scan-image.json](evidence/secret-scan-image.json) | `4a48ca272a1b33ebe6a18fdf883cbb7ad2cd7d64a7b4b942ba98a82182c3758f` |
| [evidence/secret-scan-repository.json](evidence/secret-scan-repository.json) | `ede71b28777ae909539de6a31b8dabdd44da8ff10da7fb8292dfed2b8eec2028` |
| application-image SBOM (not kept) | `7360558c347f41ba022878db6a7143c21cf537d62a39a62e4fdc1d7ea67cf88e` |
| backend-cargo SBOM (not kept) | `e8bc57bec50e9eb00c029c0b4c05263d4b48a6bcb9100cb8ddd3beba5be73682` |
| web-npm SBOM (not kept) | `a24219cd6dd1f861d9d7738028b40f2761039de9a2859e139baadcb41f4f77b3` |

The SBOMs are deterministic outputs of `generate-sbom.sh` and CI regenerates
them, so only their hashes are recorded.

## Follow-ups (not blocking)

- `deploy/compose.yaml` pins the volume name `lewo-language-profile-onboarding_postgres-data`. A different Compose project name therefore still shares the developer database, and `smoke-local.sh --up` runs `down --volumes` on it. Runtime verification needs a volume override (as above) until this changes.
- Optional minimatch 11.0.10 lockfile refresh.
- Run manual **CI** on the branch before merging, as `AGENTS.md` requires.
