# Verification

1. From the repository root, run `cargo check --locked --manifest-path backend/Cargo.toml -p identity_access --no-default-features` and repeat with `--features firebase-test-support`. Verify the related feature configurations and the full workspace Clippy command from CI. Run the two focused account-policy commands in the workflow.
2. Run the appropriate existing PostgreSQL compatibility and JWT trust tests after each owning dependency change. Run `bash deploy/scripts/dependency-advisories.sh` with the same Rust and audit tools as CI. Preserve exact-version gate evidence if a direct pinned dependency changes.
3. Run `bash deploy/scripts/verify-quickstart-filters.sh --list` and then `bash deploy/scripts/verify-quickstart-filters.sh --run`. If a selected test needs web tooling, install it using the existing lockfile and CI Node version.
4. Run `docker compose build app`, `bash deploy/scripts/record-image-digest.sh`, and `bash deploy/scripts/image-vuln-scan.sh` on that local image. Check the non-root runtime and use the existing local smoke procedure. Record actual results and the image digest. Do not publish or deploy.
