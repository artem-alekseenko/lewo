# Update the web and contract build toolchain

Read [the feature contract](spec.md). Keep each change inside the listed files and preserve existing package resolutions. Run checks at normal CPU speed. The trusted validator runs the declared Docker build. Submit the implementation draft after executor-local checks so the trusted validator can run Docker with its own capability.

## Phase 1: Update the build toolchains

- [x] T005 Restore artifacts/security/image-digest.txt byte-for-byte from the historical revision in spec.md. Verify that the browser matrix, Safari, and assistive technology evidence tests pass on the restored reference. Preserve the other evidence files and tests. (validation: web-test-unit) (depends: none)
- [x] T001 Pin web/package.json, web/package-lock.json and deploy/Containerfile to Node.js 26.14.0. Use the verified Docker image digest in spec.md. Verify that the web lockfile preserves package resolutions. The trusted Docker build must pass. (validation: docker-compose-build-app; web-typecheck; web-test-unit) (depends: T005)
- [x] T002 Update scripts/contracts/verify-generated.sh and the account-policy contracts package.json and package-lock.json to pin Node.js 26.14.0. Align the verifier assertions in test_ci_account_policy_wiring.py. Run the complete generator verifier using the new pin and confirm generated files are byte-identical. (validation: docker-compose-build-app) (depends: T001)

## Phase 2: Align verification and documentation

- [x] T003 Update the Node setup steps in ci.yml and production-candidate.yml and align the CI pin assertion in test_ci_account_policy_wiring.py. Preserve triggers and job permissions. Run the CI account-policy and production-candidate wiring tests and validate the workflow YAML. (validation: docker-compose-build-app) (depends: T001, T002)
- [x] T004 Update README.md and the account-policy spec's active Node requirement to 26.14.0. Check the documented pin against the manifests, verifier and CI jobs. Preserve the history of prior verification records. (validation: docker-compose-build-app) (depends: T003)
