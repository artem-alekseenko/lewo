# Validation record: registration and account policy

Task T024. Commands below were run in this worktree on 2026-10-09 (UTC).
Toolchain: Rust 1.97.1, Node.js 24.18.0, Docker 29.8.1, PostgreSQL 18.4
testcontainers. Web and contract commands used
`/home/artem/.nvm/versions/node/v24.18.0/bin` on `PATH`.

This record covers the T024 suites: backend, web, architecture, migration
replay/restore, redaction, and the 25-session five-minute capacity/fault
check (FR-014, SC-001 through SC-005).

## Backend, architecture, replay, restore, and redaction

`cargo test --locked --workspace --all-features` (working directory `backend`)
exited 101. It compiled the workspace and ran until
`lewo_tests` `profile_catalogue_bootstrap`. Before that failure, the
account-policy and architecture results were:

| Suite | Result |
| --- | --- |
| `account_policy` library | 53 passed |
| `us1_access_consent_and_schema_fixtures` | 8 passed |
| `us2_concurrent_sync_crash_replay_and_propagation` | 2 passed in 303.51s |
| `us2_role_isolation_restore_rights_and_cli_redaction` | 3 passed |
| `architecture_composition_boundaries` | 17 passed |
| `architecture_module_boundaries` | 26 passed |
| `architecture_schema_sql_boundaries` | 64 passed |
| `capacity_backup_restore` | 1 passed |

The concurrent binary includes exact replay, every crash boundary, 100
same-principal syncs, and grant/revoke propagation inside 300 seconds
(SC-002, SC-003), plus the new five-minute capacity test (SC-005). The role
isolation binary includes migration reapply, owned-schema restore, privilege
denial, and CLI redaction (SC-004). Architecture binaries include the
account-policy module, schema, and composition boundaries.

The workspace command stopped on
`profile_postgres_catalogue_concurrent_different_versions_leave_one_active`
(`revision_counts` were `[14, 14]`, while the assertion still expected 12).
An isolated rerun of that test failed the same way (exit 101). The approved
catalogue in the same file already requires 14 options. The assertion now
compares each version's revision count with that catalogue's option count.
The continuation command below reran that binary (39 passed) and the
`lewo_tests` binaries the failed workspace run did not reach, including
`profile_migration_smoke` (38 passed) and `profile_migration_rollback`
(2 passed).

```text
cargo test --locked --package lewo_tests --all-features \
  --test profile_catalogue_bootstrap \
  --test profile_catalogue_support_change \
  --test profile_first_save \
  --test profile_migration_rollback \
  --test profile_migration_smoke \
  --test profile_outbox_t170 \
  --test profile_repository_t097 \
  --test profile_role_invariants \
  --test profile_sequential_10000 \
  --test profile_two_client_race_1000 \
  --test rate_limit_and_input_limits \
  --test retention_cleanup \
  --test runtime_building_blocks \
  --test screen_document_capability_and_forbidden \
  --test screen_document_feature_configuration \
  --test screen_document_oversized \
  --test screen_document_safe_fallback \
  --test security_deleted_identity_digest \
  --test session_document_repository_t119
```

Exit 0. Every listed binary passed.

`cargo test --locked --package onboarding --package shared_kernel --package test_support --all-features`
then exited 0: onboarding library 307 passed, `shared_kernel` 9 passed,
`test_support` 2 passed.

`cargo fmt --all -- --check` and
`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`
exited 0 before the catalogue assertion edit, and clippy exited 0 again after
it. One intervening `cargo fmt --all -- --check` exited 1 on the unformatted
assertion; `cargo fmt --all` followed by `cargo fmt --all -- --check` then
exited 0.

## 25-session five-minute capacity and fault (SC-005)

Dedicated command, working directory `backend`:

```text
cargo test --locked --package account_policy --test us2_concurrent_sync_crash_replay_and_propagation -- --nocapture twenty_five_sessions_over_five_minutes_meet_display_and_sync_gates
```

Exit 0. One test passed in 302.96s. The same test also passed inside the
workspace run above. Measured steady state after connection warmup, excluding
external provider interaction:

```text
sc-005 sessions=25 window_ms=300300 display_n=22108 display_p95_ms=109 sync_n=22108 sync_p99_ms=164 fault=recovered
```

Requirements-display p95 was 109 ms and synchronization p99 was 164 ms, both
inside the 2 second gate. A parallel port fault returned unavailable and the
following synchronization recovered to eligible.

## Web (FR-014, SC-001, SC-004)

With Node.js 24.18.0:

| Command | Exit | Result |
| --- | --- | --- |
| `npm ci --prefix web` | 0 | 270 packages installed |
| `npm run typecheck --prefix web` | 0 | `vue-tsc --noEmit` completed |
| `npm run test:unit --prefix web` | 0 | 71 files, 692 tests passed |
| `npm run test:contract --prefix web` | 0 | 6 files, 122 tests passed |
| `npm run test:e2e --prefix web -- tests/e2e/account-keyboard.spec.ts` | 0 | 8 passed, 4 skipped |

Unit tests include access/consent fixtures, offline redaction, and account
collision coverage. The keyboard run passed on Chromium and Firefox. The 4
skips are the WebKit project, which the spec leaves as a documented follow-up
(FR-013). Playwright blocked service-worker registration for the run.

## Contracts

`bash scripts/contracts/verify-generated.sh` with Node.js 24.18.0 exited 0.
Language-profile and account-policy generation, path comparison, and
byte-hash comparison passed. `npm ci` inside that script printed the existing
TypeSpec tooling audit (4 high). The verifier still exited 0. This task did
not change those dependencies.

## Requirement coverage

- SC-001: access, consent, and time fixtures in `account_policy` library tests,
  `us1_access_consent_and_schema_fixtures`, and web unit/contract tests passed,
  including bare-token denial.
- SC-002 and SC-003: the crash, replay, 100-sync, and grant/revoke test passed.
- SC-004: CLI redaction, web offline redaction, and Chromium/Firefox keyboard
  flows passed. WebKit remains the documented follow-up.
- SC-005: 25 sessions over 300.3 seconds stayed within the latency gates, and
  the port fault failed closed then recovered.
- FR-014: the preserved backend, web, and architecture suites passed after the
  catalogue assertion correction above.

## Task T025 — quickstart, convergence, and closed production handoff

Commands below were run in this worktree on 2026-10-10 (UTC+3). Toolchain:
Rust 1.97.1 and Node.js 24.18.0
(`/home/artem/.nvm/versions/node/v24.18.0/bin`). The ambient `node` on `PATH`
before that prefix was 24.5.0 and was not used for web or contract commands.

This record covers quickstart validation and convergence for FR-012, FR-015,
and the spec Assumptions. It does not open a production gate, approve legal
text, or replace the T024 suite record above. Local fixtures still do not
certify production gates.

### Quickstart checks run for this task

`bash scripts/contracts/verify-generated.sh` exited 0. Language-profile and
account-policy generation, path comparison, and byte-hash comparison passed
on Node.js 24.18.0. The script printed the existing TypeSpec tooling audit
(4 high). The committed generated trees were unchanged. This task did not
change those dependencies.

Architecture binaries, working directory `backend`:

```text
cargo test --locked --package lewo_tests \
  --test architecture_composition_boundaries \
  --test architecture_module_boundaries \
  --test architecture_schema_sql_boundaries
```

Exit 0. Composition 17 passed, module 26 passed, schema SQL 64 passed.

Fail-closed registry and cutoff checks, working directory `backend`:

```text
cargo test --locked --package account_policy --lib -- \
  access_consent_time_matrix_and_zero_bare_token_admissions \
  entitlement_boundary_matrix_at_and_after_cutoff \
  unverified_email_and_empty_registry_never_report_eligible
cargo test --locked --package account_policy \
  --test us1_access_consent_and_schema_fixtures -- \
  empty_registry_fails_closed \
  schema_fixtures_reject_unknown_identity_fields_and_empty_eligible_registry
```

Exit 0. Library 3 passed; fixture binary 2 passed. An empty or invalid
registry returns `policy_unavailable` and never eligible. The cutoff matrix
includes the exact boundary and the one-microsecond-earlier cell.

Web, Node.js 24.18.0:

| Command | Exit | Result |
| --- | --- | --- |
| `npm ci --prefix web` | 0 | 270 packages installed |
| `npm run typecheck --prefix web` | 0 | `vue-tsc --noEmit` completed |
| `npm run test:unit --prefix web -- tests/app/env.test.ts tests/app/firebase_init.test.ts tests/account/policy_client.test.ts tests/app/firebase_auth_session.test.ts` | 0 | 4 files, 44 tests passed |

`npm ci` printed the existing web audit (2 moderate, 8 high). Those
dependencies were not changed. Two earlier unit invocations failed before
this install: one was launched from `backend` and could not find
`web/package.json` (exit 254); the next, from the repository root, failed
because `vitest` was not installed yet (exit 127). The table row is the
rerun after `npm ci`.

Static quickstart invariants exited 0: `5001_account_policy.sql` has no
`account_policy.documents` seed; `approved` defaults to false; controller and
contact are non-empty; legal `source` must be `https://lewo.app/legal/...`;
`deploy/Containerfile` build arguments are only
`VITE_FIREBASE_API_KEY`, `VITE_FIREBASE_AUTH_DOMAIN`,
`VITE_FIREBASE_PROJECT_ID`, and `VITE_FIREBASE_APP_ID`; those web sources do
not bind a service account or extra Firebase products. An earlier static
invocation failed (exit 1) because it ran with `backend` as the working
directory. The passing invocation used the repository root.

`LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL` is read only by
`backend/crates/api_runtime/src/bin/account_policy_admin.rs`.

The T024 section remains the record for the full backend workspace,
migration replay/restore, role isolation, redaction, the 25-session
five-minute capacity/fault check, web unit/contract suites, and the
Chromium/Firefox keyboard and locale run. This task did not repeat those
commands. WebKit stays the documented FR-013 follow-up. Playwright
localization and browser suites outside that T024 keyboard record were not
re-executed here.

### Convergence

`.specify/scripts/bash/check-prerequisites.sh --json --require-tasks --include-tasks`
with `SPECIFY_FEATURE_DIRECTORY=specs/004-registration-account-policy` exited 0.
Available documents: `research.md`, `data-model.md`, `contracts/`,
`quickstart.md`, `tasks.md`. Plan touch-points for the account-policy crate,
migration, HTTP route, admin binary, web account and auth modules, contracts,
Containerfile, Compose, and CI workflow are present.

Buildable feature work from the spec, plan, and T001–T024 is present and
covered by the checks above plus the T024 record. Spec Assumptions, research
clarification, and the quickstart treat approved legal text, controller and
contact, retention inventory, operator-ID convention, lifecycle UX, support
email, OAuth publication, and live deployment as owner production gates, not
implementation blockers. No convergence tasks were appended. `tasks.md` and
`development-baseline.json` already contained a system completion marker for
this task and were not edited.

### Closed production gates

Every gate below stays **closed**. This record is not a pass.

| Gate | Status | Evidence |
| --- | --- | --- |
| Approved legal texts | closed | No document seed. Unapproved or empty registry fails closed (FR-012). Fixtures are non-production. |
| Controller and contact | closed | Schema rejects blank values. No owner-approved production configuration is stored. |
| Evidence retention and legal inventory | closed | `threat-privacy.md`: owner approval required; no compliance claim. |
| Operator ID convention | closed | Mutations require an operator ID. The final production convention is still an owner prerequisite. |
| Deletion, disable, and reactivation UX | closed | Spec Assumptions: owner gate. |
| Support email | closed | Spec Assumptions: owner gate. |
| OAuth publication and provider smoke | closed | No Firebase Console change. Research: provider smoke remains a production gate. |
| Production browser and assistive-technology evidence | closed | Local keyboard evidence is not a production matrix pass. The recorded image is still the stale T297 digest. |
| `www.lewo.app` redirect-only hosting | closed | Canonical origin remains `https://lewo.app`. Live DNS, TLS, and redirect hosting were not changed. |
| Deployment, VPS, Vault, DNS, TLS, Ansible, push, `config-cherryserver` | closed | Not performed. |

### New immutable release candidate

`artifacts/security/image-digest.txt` is still
`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`.
`artifacts/rollout/rc-summary.md` already marks that T297 image superseded and
requires a new immutable RC before any production gate can pass. This task did
not build, tag, or publish an image.

The future image must be a new immutable build. `deploy/Containerfile` binds
Firebase `authDomain`, `projectId`, and `appId`, plus the protected API key,
at build time and fails closed when any of those arguments is missing. The
key is not a committed value and is not a runtime web config file. No
service-account JSON is mounted. Public production identifiers for that later
build are the owner inputs in
`artifacts/rollout/config-cherryserver-production-handoff.md`. The k6 fixture
binary stays off the default production stage.

### Owner inputs still required

These remain owner inputs. They are not invented here and they do not open
the gates above.

- Final operator ID convention. The owner is the sole operator initially.
- Approved Terms and Privacy texts, with controller and contact.
- Evidence-retention, processing, and cookie inventories before any production
  retention claim.
- Deletion, disable, and reactivation UX, and the support email.
- OAuth publication and actual provider linking evidence.
- A new immutable RC built with the protected API key and the public Firebase
  `authDomain`, `projectId`, and `appId` from the production handoff.
- Separate authorization before any deployment or `config-cherryserver` change.

Spec Assumptions already state that Firebase Authorized domains and linking
configuration exist and that the instruction to add `lewo.app` is fulfilled.
This task did not re-check the Firebase console. That assumption does not
publish OAuth or open the provider-smoke gate.

### Requirement coverage

- FR-012: missing or unapproved legal configuration fails closed in domain,
  application, and schema checks. No production legal approval is claimed.
- FR-015: canonical `https://lewo.app` remains the legal source and contract
  server URL. The image build binds only the four public Firebase fields, with
  the API key protected at build time. The recorded image is the stale T297
  digest; a new RC is required and was not produced.
- Spec Assumptions: owner inputs are documented as closed gates. No deployment
  or infrastructure repository edit was made.
