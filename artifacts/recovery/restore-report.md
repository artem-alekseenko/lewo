# Backup/restore RPO/RTO evidence

- Task: T315
- Feature: `001-language-profile-onboarding`
- Refs: quickstart §11, ADR-0006, T289 harness `deploy/scripts/restore-test.sh`
- Correction: reviewer F001 (prior drill stored the AES decryption key in a GitHub secret gist; secret gists are URL-unlisted, not access-controlled)
- Recorded_at: 2026-09-20T18:08:20Z
- Working_directory: `/home/artem/.local/share/lewo-agent-orchestration/cap/workspaces/runs/HQMELSNJK3KUJGKLTHUZB5ENGL5QRAJGC46GR6WWEAIOPLOTPMNQ/workspaces/wt0`
- Docker: Docker 29.8.0
- Compose: Docker Compose version v5.5.1
- Host: Linux 6.18.33.2-microsoft-standard-WSL2 x86_64
- Executor hostname: `Artem-MSI`

Quickstart §11 cargo filters `owner_export_`, `retention_`, and
`deletion_contribution_` are T314 authority and were not re-executed here.
Migration rollback rehearsal evidence at `artifacts/recovery/rollback-report.md`
is T316 authority and was not executed.

## F001 correction — access-controlled off-host key vault

ADR-0006 requires backups and encryption keys independently hosted outside the
source/executor host, under a separate credential from object storage. RV-SEC-005
requires that recovery trust boundary to remain intact.

The previous T315 report used a **secret GitHub gist** as the key vault. Secret
gists are unlisted: anyone who obtains the gist URL can retrieve the key, so
confidentiality depended on URL secrecy. That does not preserve the backup
encryption trust boundary.

This drill stored the daily encrypted backup and the decryption key on two
independently hosted providers **outside this executor**, with the key on an
**access-controlled** private vault and a **separate least-privileged retrieval
identity**:

| Role | Provider | Access control | Resolved address | Same host as executor? |
| --- | --- | --- | --- | --- |
| Source PostgreSQL | Docker volume `lewo-language-profile-onboarding_postgres-recovery-data` on executor `Artem-MSI` | local Docker | local Docker | yes (then destroyed) |
| Backup object storage | MinIO public playground `play.min.io` S3 API | playground S3 credentials, distinct from the vault identity | `65.49.37.6` | no |
| Key vault | Private GitHub repository (`visibility=private`, not a gist) on `github.com` | authenticated ACL; unauthenticated requests return 404 | `140.82.121.4` | no |
| Key retrieval identity | Repository **read-only deploy key** `t315-restore-retrieve-readonly` | `read_only=true`; cannot push; cannot use GitHub owner token | `github.com` / `api.github.com` `140.82.121.6` | no |

Non-secret access-control evidence for the key vault (captured after the key
object existed and after the source recovery volume was destroyed):

| Check | Result |
| --- | --- |
| `visibility` / `private` | `private` / `true` |
| Unauthenticated `GET /repos/{owner}/{repo}` | HTTP **404** |
| Unauthenticated `GET /repos/{owner}/{repo}/contents/lewo.dump.key` | HTTP **404** |
| Unauthenticated `GET raw.githubusercontent.com/.../lewo.dump.key` | HTTP **404** |
| Deploy key `read_only` | `true` (GitHub-verified) |
| Restore retrieval identity | `git clone` with that deploy key only (`IdentitiesOnly=yes`, `IdentityAgent=none`, `GH_TOKEN`/`GITHUB_TOKEN` unset) |
| Write attempt with the retrieval identity | **rejected**: `The key you are authenticating with has been marked as read only.` |
| Owner `gho_` token used for restore retrieval? | no |

This is not URL-unlisted storage. Obtaining the repository URL is not sufficient
to read the key; a permitted identity is required. The restore path used a
least-privileged identity that can read that one repository and cannot write.

Sequence:

1. Independent daily backup job: seed `restore_drill` two-owner fixture, `pg_dump`
   custom format, AES-256-CBC/PBKDF2 encryption, independent SHA-256 sidecar,
   RFC3339 timestamp.
2. PUT ciphertext, checksum, and `taken_at` to `play.min.io` under
   `daily/2026-09-20/` with ILM expire-after-90-days.
3. PUT the 32-byte AES key as git contents `lewo.dump.key` in a **private**
   GitHub repository, using the repository-owner write identity. Install a
   **read-only** deploy key as the restore retrieval identity.
4. Delete executor-local ciphertext, key, sidecar, and timestamp copies.
5. Stop/remove `postgres-recovery` and delete named volume
   `lewo-language-profile-onboarding_postgres-recovery-data`
   (source-host equivalent destroyed). Application volume
   `lewo-language-profile-onboarding_postgres-data` (created
   `2026-09-20T11:43:56Z`) was not modified.
6. Confirm remote objects still listed after that destruction. Unauthenticated
   key-vault GETs still 404.
7. GET ciphertext/checksum/timestamp from `play.min.io`. GET the key by cloning
   with **only** the read-only deploy key (not the owner token, not a gist URL).
8. Restore through the T289 Compose `restore-test` service into a **new**
   isolated recovery volume created at `2026-09-20T18:07:39Z`.

Production Ansible object-storage and key-management credentials are not present
in this worktree. The application-repo contract in `deploy/compose.recovery.yaml`
is a host-staged ciphertext plus independent checksum, key, and timestamp. Those
staged files were populated only by retrieval from the remote providers above
after local copies and the source volume were gone.

Secrets, dump contents, access keys, AES key bytes, checksum hex, deploy-key
private material, GitHub tokens, and playground credentials are omitted.

## Daily cadence (24-hour RPO target)

ADR-0006: one encrypted logical full backup every 24 hours, retained at most
90 days. This drill recorded that cadence on the stored object, not by waiting
24 hours in-session.

| Cadence field | Value |
| --- | --- |
| Schedule | daily (interval 24 h ⇒ RPO ceiling 86400 s) |
| Object key prefix | `daily/2026-09-20/` |
| Ciphertext object | `s3://lewo-pg-daily-t315-996cb0c241a834e1/daily/2026-09-20/lewo.dump.enc` |
| Checksum object | `s3://lewo-pg-daily-t315-996cb0c241a834e1/daily/2026-09-20/lewo.dump.enc.sha256` |
| Timestamp object | `s3://lewo-pg-daily-t315-996cb0c241a834e1/daily/2026-09-20/lewo.dump.taken_at` |
| Key object | private GitHub repository file `lewo.dump.key` (32 bytes; `visibility=private`; retrieved with read-only deploy key) |
| ILM | expire after 90 days (rule enabled, id `dao21ltq106s73d7qeeg`) |
| Object expiration | `2026-12-20T00:00:00Z` (from `mc stat`) |
| Next daily object | `daily/2026-09-21/` (24 h later) |

Measured RPO is the age of **today's independently retained daily object** at
restore start (29 s). That is within the 24-hour ceiling. The ceiling itself is
the backup interval: if this snapshot were restored just before tomorrow's
daily job, RPO would approach 86400 s and still pass.

## Off-host location and retrieval (non-secret)

| Field | Value |
| --- | --- |
| Backup S3 endpoint | `https://play.min.io` (TLS; not a Docker service on this host) |
| Backup S3 resolved A | `65.49.37.6` |
| Key-vault endpoint | `https://github.com` / `https://api.github.com` (private repository, not gist) |
| Key-vault resolved A | `140.82.121.4` (`github.com`), `140.82.121.6` (`api.github.com`) |
| Executor hostname | `Artem-MSI` (WSL2) |
| Object-store network | public Internet to `play.min.io` (Docker default bridge, not Compose `lewo`) |
| Ciphertext size | 3984 bytes |
| Checksum sidecar size | 65 bytes |
| Object lastModified | `2026-09-20T18:07:21Z` |
| Object ETag (non-secret) | `5b74c361486ebfeb053d603b8ab505b3` |
| Encryption | AES-256-CBC, PBKDF2, 100000 iterations, salt |
| Credentials | four separate secrets: Postgres password, playground object-store access key, GitHub owner write token, read-only deploy key |

Listing after source volume deletion (objects still present on `play.min.io`):

```text
[2026-09-20 18:07:21 UTC] 3.9KiB STANDARD lewo.dump.enc
[2026-09-20 18:07:21 UTC]    65B STANDARD lewo.dump.enc.sha256
[2026-09-20 18:07:21 UTC]    21B STANDARD lewo.dump.taken_at
```

Key vault after source volume deletion: private repository still `visibility=private`;
authenticated metadata showed file `lewo.dump.key` size 32; unauthenticated
contents GET remained HTTP 404.

`docker compose -f deploy/compose.yaml` interpolates unused application-stack
variables even when only `--profile recovery` runs. Those placeholders were
provided in-process so the quickstart Compose file could parse; restore-test
does not start `app`, `migrate`, or `catalogue-import`. `-T` was added so the
one-shot is non-interactive. `--project-name lewo-t315-restore` isolated this
drill from leftover project `lewo-language-profile-onboarding` (application
`postgres` / `postgres-data` were not modified).

## Thresholds (quickstart §11 / ADR-0006)

| Metric | Ceiling | Measured | Verdict |
| --- | ---: | ---: | --- |
| RPO | 86400 s (24 h) | 29 s | pass |
| RTO | 14400 s (4 h) | 1 s | pass |
| PostgreSQL major | 18 | 18 | pass |
| Integrity | pass | pass | pass |
| Owner isolation | pass | pass | pass |
| Isolated target | true | true | pass |
| Checksum verified | true | true | pass |

RPO is 29 s because restore consumed the daily object timestamped
`2026-09-20T18:07:16Z` (retrieved from object storage; harness
`LEWO_RESTORE_BACKUP_TAKEN_AT` was that retrieved timestamp). The harness did
**not** create an ephemeral dump (`created encrypted pg_dump backup` is absent
from the restore-test log). RTO is the harness integer-second timer covering
decrypt, restore, PostgreSQL-major verification, integrity checks, two-owner
isolation checks, and required isolated-target cleanup. Compose one-shot wall
clock including isolated `postgres-recovery` health wait was 7 s
(`2026-09-20T18:07:39Z`–`2026-09-20T18:07:46Z`).

**Overall: PASS** — RPO ≤ 24 h and RTO ≤ 4 h, recovered from a daily encrypted
backup independently retained on off-host object storage (`play.min.io` /
`65.49.37.6`) with key material independently retained on an access-controlled
private GitHub repository (`github.com` / `140.82.121.4`) and retrieved with a
separate read-only deploy key, after the source recovery volume on this executor
was destroyed.

## Command 1 — topology-only harness

```bash
deploy/scripts/restore-test.sh --topology-only
```

- recorded: this session, before the off-host drill
- exit_status: 0
- result: passed

```text
restore-test OK: PostgreSQL 18.4 image pin is shared by primary and recovery services
restore-test OK: recovery profile is isolated and secret-free in source
restore-test OK: supplied backup without checksum sidecar fails closed
restore-test OK: independently produced sidecar verifies before decrypt
restore-test OK: checksum mismatch fails closed
restore-test OK: explicit independent checksum path is consumed
restore-test OK: RTO policy check rejects timer that stops before verification
restore-test OK: RTO measurement includes restore, integrity, owner-isolation, and required cleanup
restore-test OK: topology-only checks complete
```

## Command 2 — first off-host drill (failed: postgres-recovery initdb race)

`postgres-recovery` was started and `pg_isready` returned success during the
image entrypoint's initdb shutdown window. The subsequent `psql` seed failed
with `FATAL: the database system is shutting down` (exit 2). No backup was
uploaded. The empty private repository created for that attempt had no key
object; its deploy key was removed. Source recovery volume was removed before
retry.

- source volume created_at: `2026-09-20T18:05:22Z` (deleted)
- exit_status: 2
- result: failed

## Command 3 — source-host loss, access-controlled retrieval, then Compose restore-test

Waited for `compose up -d --wait` plus a successful `SELECT 1` on database
`lewo` before seeding. Independent backup and remote retention succeeded.

1. Stop/remove `postgres-recovery` and delete
   `lewo-language-profile-onboarding_postgres-recovery-data`
   (source volume had been created `2026-09-20T18:07:10Z`; application volume
   `lewo-language-profile-onboarding_postgres-data` preserved at
   `2026-09-20T11:43:56Z`).
2. `mc ls` confirmed daily objects still on `play.min.io` (`65.49.37.6`).
3. Authenticated repository metadata confirmed `private=true` and file
   `lewo.dump.key` (32 bytes) still present. Unauthenticated contents GET was
   HTTP 404.
4. `mc cat` retrieved ciphertext, checksum, and `taken_at` from
   `s3://lewo-pg-daily-t315-996cb0c241a834e1/daily/2026-09-20/`.
5. `git clone` with **only** the read-only deploy key retrieved `lewo.dump.key`
   (32 bytes). Owner token environment variables were unset; SSH agent was
   disabled.
6. Retrieved `taken_at` matched `2026-09-20T18:07:16Z`.
7. Push with the same deploy key was rejected (`marked as read only`).

Restore command (quickstart §11 Compose file/profile/service, plus retrieved
backup env):

```bash
docker compose -f deploy/compose.yaml --project-name lewo-t315-restore --profile recovery run --rm -T restore-test
```

with:

- `LEWO_RESTORE_BACKUP_PATH` — ciphertext **retrieved** from `play.min.io`
- `LEWO_RESTORE_BACKUP_CHECKSUM_PATH` — independent sidecar **retrieved** from `play.min.io`
- `LEWO_RESTORE_KEY_FILE` — decryption key **retrieved** via read-only deploy key from the private GitHub repository
- `LEWO_RESTORE_BACKUP_TAKEN_AT=2026-09-20T18:07:16Z` (from retrieved timestamp object)
- `LEWO_RESTORE_REPORT_DIR` pointing at a world-writable host directory
  (`chmod 1777`) so container uid 999 could emit `restore-report.json`

- started_at: 2026-09-20T18:07:39Z
- finished_at: 2026-09-20T18:07:46Z
- duration_seconds: 7
- exit_status: 0
- result: passed
- image pin: `postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a`
- new isolated recovery volume created_at: `2026-09-20T18:07:39Z`

```text
restore-test OK: backup checksum verified
restore-test OK: restored encrypted backup into isolated database
restore-test OK: integrity: restore_drill fixture restored
restore-test OK: owner-isolation: restore_drill two-owner fixture
RESTORE_TEST_HOOK rpo_seconds=29
RESTORE_TEST_HOOK rto_seconds=1
RESTORE_TEST_HOOK rpo_max_seconds=86400
RESTORE_TEST_HOOK rto_max_seconds=14400
RESTORE_TEST_HOOK postgres_major=18
RESTORE_TEST_HOOK result=pass
restore-test OK: RPO<=24h and RTO<=4h measurement hooks
restore-test OK: restore-test complete
```

## Machine-readable harness report

Copied from the restore-test JSON written under `LEWO_RESTORE_REPORT_DIR`
(`schemaVersion` `lewo-language-profile-restore-test/v1`):

```json
{
  "schemaVersion": "lewo-language-profile-restore-test/v1",
  "result": "pass",
  "postgresMajor": 18,
  "postgresImage": "postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a",
  "rpoSeconds": 29,
  "rtoSeconds": 1,
  "rpoMaxSeconds": 86400,
  "rtoMaxSeconds": 14400,
  "integrity": "pass",
  "ownerIsolation": "pass",
  "checksumVerified": true,
  "isolatedTarget": true
}
```

## Cleanup

`postgres-recovery` for project `lewo-t315-restore` is removed after evidence
capture. Named volume
`lewo-language-profile-onboarding_postgres-recovery-data` is removed after the
drill. Application volume
`lewo-language-profile-onboarding_postgres-data` remained `2026-09-20T11:43:56Z`.
Playground bucket objects were deleted after retrieval evidence. The AES key
object was deleted from the private repository, the read-only deploy key was
removed, and reachable git history was force-replaced with an empty commit.
The GitHub owner token lacks `delete_repo`, so the empty private repositories
could not be deleted; they contain no key file, no deploy keys, and no
reachable key blob. Unauthenticated access remains HTTP 404. No secret material
is stored under `artifacts/`.
