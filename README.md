# Local run

The local application is the Compose topology in `deploy/compose.yaml`.
Build the application image from the current tree, then start it and check health:

```bash
docker compose build app
bash deploy/scripts/smoke-local.sh --up
```

`docker compose build app` writes `lewo-language-profile-onboarding:local`.
`--up` does not rebuild that image. It removes the local PostgreSQL volume,
then runs `docker compose -f deploy/compose.yaml up -d` and probes health.
The volume belongs to the Compose project: with `COMPOSE_PROJECT_NAME=<name>`,
`--up` recreates `<name>_postgres-data` and leaves the default volume alone.
Compose pins PostgreSQL 19; a plain `docker compose up` on a volume left by
PostgreSQL 18 starts an empty cluster beside the old data, so remove
`lewo-language-profile-onboarding_postgres-data` first or use `--up`.
Reuse an existing image only when it was built from the same tree. An older
image applies an older migration ledger, and `login-roles` then fails because
the current script expects capability roles from that ledger, including
`lewo_account_policy_runtime` from migration 5001.

The application listens on [http://127.0.0.1:8080](http://127.0.0.1:8080).
The same origin serves the API and the built web client.
`/live` reports process health. `/ready` reports PostgreSQL and signing-key readiness.

Use this stack only locally. Do not point it at production credentials, signing
keys, identity data, or backups.

## Prerequisites

- Docker Engine with Docker Compose v2.
- Python 3, used by the smoke script to probe `/live` and `/ready`.
- Node.js from `.nvmrc` (`nvm use` in any directory) and npm, only for the Vue dev server below.
  The version is pinned in `web/package.json`.

Rust on the host is not required for this start. The image build uses the
toolchain in `rust-toolchain.toml` (Rust 1.97.1).

## What the start command configures

`deploy/compose.yaml` refuses to start when required runtime values are missing.
When those values are unset, `deploy/scripts/smoke-local.sh --up` fills local-smoke
defaults and does not print them:

- public Firebase client identifiers for the image build;
- `LEWO_FIREBASE_PROJECT_ID=lewo-local-smoke` and `LEWO_TRUSTED_PROXY_PEER=127.0.0.1`;
- URL-safe database passwords for the local PostgreSQL roles;
- a temporary directory of 32-byte HMAC files when `LEWO_KEY_MATERIAL_DIR` is unset
  (`deleted-identity.hmac`, `operation-digest.hmac`, `event-digest.hmac`,
  `timing-anchor.hmac`).

Exported values are kept. The HMAC files are local material for this stack, not
production keys.

Startup order is fixed by Compose: PostgreSQL becomes healthy, `migrate` applies
the reviewed ledger, `login-roles` creates the capability logins, `catalogue-import`
publishes the embedded catalogue, then `app` starts. The app process runs as
numeric user 65532 and does not migrate on startup.

## Stop

Stop the Vue dev server with Ctrl+C in the terminal where `npm run dev` is
running. That releases port 5173 and leaves the Compose stack running.

Stop the Compose stack from any shell:

```bash
docker ps -q --filter label=com.docker.compose.project=lewo-language-profile-onboarding \
  | xargs -r docker stop
```

This stops the application, PostgreSQL, and the collector, and releases port
8080. The local database volume stays. One-shot migrate, login-roles, and
catalogue-import containers are already exited.

`deploy/scripts/smoke-local.sh` fills the Compose variables only for its own
process. A later `docker compose -f deploy/compose.yaml down` in a new shell
fails interpolation before it can stop anything. The project-label command
above does not read that file.

Remove the stopped containers and the project network:

```bash
docker ps -aq --filter label=com.docker.compose.project=lewo-language-profile-onboarding \
  | xargs -r docker rm
docker network rm lewo-language-profile-onboarding_lewo
```

Delete the local PostgreSQL volume as well:

```bash
docker volume rm lewo-language-profile-onboarding_postgres-data
```

The next `bash deploy/scripts/smoke-local.sh --up` deletes that volume before
it starts.

## Checks that do not recreate the stack

```bash
bash deploy/scripts/smoke-local.sh --http-only
bash deploy/scripts/smoke-local.sh --topology-only
```

`--http-only` probes `/live` and `/ready` on `LEWO_SMOKE_BASE_URL`
(default `http://127.0.0.1:8080`). `--topology-only` checks the Compose file,
Containerfile, and onboarding feature seed. It does not start Docker.

## Vue dev server

The container already serves the built client at port 8080. To work on the
Vue client with Vite while that stack is running:

```bash
npm ci --prefix web
npm run dev --prefix web
```

Vite listens on [http://127.0.0.1:5173](http://127.0.0.1:5173) and proxies
`/api` to `http://127.0.0.1:8080`. Port 5173 is fixed.

## Updating Node.js

The root `.nvmrc` is the only hand-edited Node.js version. Manifests accept
any release of that major (`>=26 <27`).

```bash
python3 -I scripts/node-update latest    # or an exact version, e.g. 26.16.0
nvm install && nvm use
python3 -I scripts/node-update --check   # CI runs the same check
```

The tool rewrites the derived pins: the orchestrator release checksums, the
lifecycle default, the systemd fixtures and the web image digest. Then run the
orchestrator, web and contract checks and open a pull request. A new major
version also needs the `engines` ranges changed. The production orchestrator
host changes only after an approved deployment.

## CI and releases

Production uses verified prebuilt candidates. For a same-repository
PR to `main` that requires a release, prepare the image before merging and
verify that GitHub Actions reports `production-candidate/readiness` as
successful on the current PR head.
If the status stays pending after an automatic build, run **Prepare production
candidate** directly as described in the runbook. After merge, **CI** verifies
the candidate for the final `main` tree and sends it to the **Deploy lewo.app**
receiver in `config-cherryserver`. The runbook covers recovery and return to v1.
[Production release runbook](deploy/ansible/production-image-release.md)

If a commit is already on `main` after a direct push and needs a production
release, prepare a candidate for the current `main` SHA and promote it through
**CI**. [Release the current `main`](deploy/ansible/production-image-release.md#выпуск-текущего-main)

Run the full Rust, web and quickstart suites on demand through **CI** with
`revision`, `source_run` and `source_attempt` blank.

A push to `test` runs **Deploy test.lewo.app** and uses the pushed commit's
`Containerfile` and the separate `lewo-test` Firebase project.
[Test release runbook](deploy/isolated-test/release-runbook.md)

## Where this is specified

- Runtime topology: `deploy/compose.yaml`
- Start and health checks: `deploy/scripts/smoke-local.sh`
- Feature acceptance gates, not this start procedure:
  `specs/001-language-profile-onboarding/quickstart.md`
