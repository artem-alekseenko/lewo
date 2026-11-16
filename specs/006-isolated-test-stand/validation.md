# Validation record: isolated test stand

Part 1 (T011). The image build below was run in this worktree on 2026-11-16
21:12–21:16 UTC (2026-11-17 00:12–00:16 UTC+3). Docker server 29.9.3. On
2026-11-16 21:24 UTC the same local image was inspected again, and the
isolated network, volume, database, migration, and registry SQL were run
again. This part records those commands and their results. No image was
pushed, and nothing was deployed to a host, to `config-cherryserver`, or to
production `lewo.app` / `lewo-prod`.

This part records the local isolated image build, its fresh image digest,
separate test data and secrets, and the local-only document registry after
`migrate`. The public Vite values below are synthetic client identifiers for
this local image (`lewo-test` project id and auth domain, plus stand-in API
key and app id). Database passwords and HMAC bytes were kept in mode-`0600`
files outside the repository and are not copied here.

## Isolated image build

Working directory: repository root.

```text
docker build -f deploy/Containerfile --target production --progress=plain \
  --build-arg VITE_FIREBASE_API_KEY=lewo-test-local-public-api-key \
  --build-arg VITE_FIREBASE_AUTH_DOMAIN=lewo-test.firebaseapp.com \
  --build-arg VITE_FIREBASE_PROJECT_ID=lewo-test \
  --build-arg VITE_FIREBASE_APP_ID=1:0:web:lewotestlocal \
  --build-arg VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test \
  -t lewo-isolated-test-stand:local .
```

Exit 0. Elapsed about 109 seconds. The web stage ran
`vue-tsc --noEmit && vite build` and emitted `dist/legal/terms/index.html` and
`dist/legal/privacy/index.html`. The Rust stage finished the release build of
`api_runtime`, `migrate`, `import_catalogue`, `account_policy_admin`, and
`provision_k6_identities`. Build-args were only those public Vite identifiers.
No database URL and no HMAC material were passed as build-args.

Local tag: `lewo-isolated-test-stand:local`.

```text
docker image inspect lewo-isolated-test-stand:local --format \
  'Id={{.Id}} Created={{.Created}} User={{.Config.User}} RepoDigests={{json .RepoDigests}} RepoTags={{json .RepoTags}}'
```

Exit 0.

| Field | Result |
| --- | --- |
| Image id (fresh digest) | `sha256:de12ba36a4280e54aec2e400bb1219e93d092917a3bf074273ea7f3d2532b72a` |
| Created | `2026-11-16T21:14:39.501456878Z` |
| User | `65532:65532` |
| RepoTags | `lewo-isolated-test-stand:local` |
| RepoDigests | `lewo-isolated-test-stand@sha256:de12ba36a4280e54aec2e400bb1219e93d092917a3bf074273ea7f3d2532b72a` |

The image id is the digest BuildKit exported as the manifest list for this
build. It is not the previously present local tag
`lewo-language-profile-onboarding:local`
(`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`),
which was unchanged after the build. It is also not
`lewo:local-test-30c0de3`
(`sha256:e4124262cdefbc8bd079b7dfb17609e8c74b480364d0938f869a218bca094f6e`).
`RepoDigests` names no registry host. No `docker push` was run. BuildKit's
local name `docker.io/library/lewo-isolated-test-stand:local` is the engine
tag, not a registry upload.

Image `Config.Env`, printed again on 2026-11-16 21:24 UTC:

```text
docker image inspect lewo-isolated-test-stand:local --format '{{range .Config.Env}}{{println .}}{{end}}'
```

```text
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt
LEWO_STATIC_ASSETS_ROOT=/var/lewo/web/dist
LEWO_HTTP_BIND_ADDR=0.0.0.0:8080
TMPDIR=/tmp
```

There is no database URL and no HMAC path in the image environment. The
image's container bind address is the existing Containerfile setting; this
validation did not publish that port on the host.

History scan run on 2026-11-16 21:24 UTC against the same image id. `grep`
found no match, which this check treats as the passing result:

```text
docker image history --no-trunc lewo-isolated-test-stand:local --format '{{.CreatedBy}}' \
  | grep -E 'postgres://|\.hmac|BEGIN |AKIA|AIza'
```

Result: `no secret-shaped history line`.

`$work` below is the mode-`0700` directory created outside the repository in
the registry section. One inspect container was created, the dist tree was
copied, the key-path copy failed because `/run/lewo/keys` is absent
(`image_key_mount=absent`), and that container was removed. The page checks
then ran on the copied tree.

## Static drafts inside the image

```text
docker create --name lewo-t011-inspect lewo-isolated-test-stand:local
mkdir -p "$work/dist"
docker cp lewo-t011-inspect:/var/lewo/web/dist/. "$work/dist/"
docker cp lewo-t011-inspect:/run/lewo/keys "$work/keys-from-image"
docker rm lewo-t011-inspect
find "$work/dist/legal" -type f | sort
grep -c 'Non-production test draft, not an approved production legal text.' \
  "$work/dist/legal/terms/index.html"
grep -c 'Non-production test draft, not an approved production legal text.' \
  "$work/dist/legal/privacy/index.html"
grep -c 'test-draft-terms-1' "$work/dist/legal/terms/index.html"
grep -c 'test-draft-privacy-1' "$work/dist/legal/privacy/index.html"
grep -o 'lewo-test' "$work/dist/assets/"*.js | wc -l
grep -c 'postgres://' "$work/dist/assets/"*.js || true
grep -R -c 'postgres://' "$work/dist" || true
find "$work/dist" -name '*.hmac' | wc -l
```

| Check | Result |
| --- | --- |
| `legal/terms/index.html` and `legal/privacy/index.html` | both present |
| Marker count in the terms page | 3 |
| Marker count in the privacy page | 3 |
| `test-draft-terms-1` line count in the terms page | 2 |
| `test-draft-privacy-1` line count in the privacy page | 2 |
| `lewo-test` occurrences in the JS bundle | 7 |
| `postgres://` in the JS bundle | 0 |
| `postgres://` under the copied dist | 0 on every file |
| `*.hmac` under the copied dist | 0 files |

Those `/legal/` pages are emitted only when the Vite pair is exactly
`VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test` and
`VITE_FIREBASE_PROJECT_ID=lewo-test`.

## Separate test data and the local-only registry

Commands in this section were run on 2026-11-16 21:24 UTC. Secret values stay
in the shell variables and the mode-`0600` files. They are not printed here.

```text
umask 077
work="$(mktemp -d /tmp/lewo-t011-XXXXXX)"
mkdir -p "$work/keys"
for name in deleted-identity.hmac operation-digest.hmac event-digest.hmac timing-anchor.hmac; do
  openssl rand -out "$work/keys/$name" 32
  chmod 600 "$work/keys/$name"
done
stat -c '%a %s %n' "$work/keys"/*
```

`$work` was mode `700`. Each HMAC file was mode `600` and 32 bytes:
`deleted-identity.hmac`, `event-digest.hmac`, `operation-digest.hmac`,
`timing-anchor.hmac`. They were not mounted into the image and were not
copied into `dist`.

```text
pass="$(openssl rand -hex 24)"
printf 'POSTGRES_PASSWORD=%s\nPOSTGRES_USER=lewo_migrate\nPOSTGRES_DB=lewo\nPGPASSWORD=%s\n' \
  "$pass" "$pass" > "$work/pg.env"
printf 'LEWO_DATABASE_MIGRATION_URL=postgres://lewo_migrate:%s@lewo-t011-pg:5432/lewo\n' \
  "$pass" > "$work/migrate.env"
chmod 600 "$work/pg.env" "$work/migrate.env"
```

Both env files were mode `600`. The password value was not printed.
`migrate_output_contained_password=no`.

Network, volume, and unpublished database:

```text
docker network create lewo-t011-isolated
docker volume create lewo-t011-isolated-pg
docker run -d --name lewo-t011-pg --network lewo-t011-isolated \
  --env-file "$work/pg.env" \
  -v lewo-t011-isolated-pg:/var/lib/postgresql \
  postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a
```

| Command | Result |
| --- | --- |
| `docker network create` | exit 0, network id `b22398f356ff3b0fe0d522948abd1d20cf56f371dcb9a6fe31d8937dd1ff8e00` |
| `docker volume create` | exit 0, name `lewo-t011-isolated-pg` |
| `docker run -d` | exit 0, container id `b2bf6bc3e5af1699709be618ed98b45ede6ff2b28473d263ac0adf4d15a38ed9` |

Readiness, with no host port published:

```text
docker exec lewo-t011-pg pg_isready -U lewo_migrate -d lewo
docker inspect lewo-t011-pg --format '{{json .HostConfig.PortBindings}}'
docker inspect lewo-t011-pg --format '{{range .Mounts}}{{.Name}} -> {{.Destination}}{{end}}'
```

`pg_isready` was polled up to 40 times, one second apart, and succeeded
(`postgres_ready=1`). `HostConfig.PortBindings` was `{}`. The mount was
`lewo-t011-isolated-pg -> /var/lib/postgresql`.

Before cleanup, this volume listing showed the new volume beside the existing
production-local volume, which was not mounted by `lewo-t011-pg`:

```text
docker volume ls --format '{{.Name}}' \
  | grep -E 'lewo-t011-isolated-pg|lewo-language-profile-onboarding_postgres-data'
```

Output:

```text
lewo-language-profile-onboarding_postgres-data
lewo-t011-isolated-pg
```

Migration, using the env file and not a printed URL:

```text
docker run --rm --network lewo-t011-isolated --env-file "$work/migrate.env" \
  --entrypoint /app/migrate \
  lewo-isolated-test-stand:local
```

Exit 0. Stdout:

```text
migrate ok: newly applied 28 of 28 reviewed migrations
```

Stderr was empty.

Registry SQL, from `psql` in the pinned PostgreSQL image. Password and host
came from the env file (`PGHOST=lewo-t011-pg`, `PGUSER=lewo_migrate`,
`PGDATABASE=lewo`). Alignment spaces that `psql` prints after column names
are omitted below; the values are the ones `psql` returned.

```text
docker run --rm --network lewo-t011-isolated --env-file "$work/pg.env" \
  -e PGHOST=lewo-t011-pg -e PGUSER=lewo_migrate -e PGDATABASE=lewo \
  --entrypoint psql \
  postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a \
  -v ON_ERROR_STOP=1 \
  -c "SELECT count(*) AS document_rows FROM account_policy.documents;" \
  -c "SELECT count(*) AS approved_rows FROM account_policy.documents WHERE approved;" \
  -c "SELECT count(*) AS test_origin_rows FROM account_policy.documents WHERE source LIKE '%test.lewo.app%';" \
  -c "SELECT count(*) AS production_origin_rows FROM account_policy.documents WHERE source LIKE '%://lewo.app/%';" \
  -c "SELECT count(*) AS beta_rows FROM account_policy.beta_revisions;" \
  -c "SELECT bool_or(pg_get_constraintdef(oid) LIKE '%test[.]lewo[.]app%') AS schema_allows_test_origin FROM pg_constraint WHERE conrelid = 'account_policy.documents'::regclass;"
```

Exit 0. Each statement returned one row:

| Column | Value |
| --- | --- |
| `document_rows` | 0 |
| `approved_rows` | 0 |
| `test_origin_rows` | 0 |
| `production_origin_rows` | 0 |
| `beta_rows` | 1 |
| `schema_allows_test_origin` | `t` |

The legal registry on this database is empty. The single beta-revision row is
the 5001 cutoff, not a legal document. Migration 5003 allows the test origin
in the schema check (`t` is PostgreSQL true), and this run inserted no
document row. The registry was reachable only on that local Docker network.

The script exit trap removed the database and the secret files. Its stdout
was discarded:

```text
docker rm -f lewo-t011-pg
docker rm -f lewo-t011-inspect
docker volume rm lewo-t011-isolated-pg
docker network rm lewo-t011-isolated
rm -rf "$work"
```

Follow-up:

```text
docker ps -a --filter name=lewo-t011 --format '{{.Names}} {{.Status}}'
docker volume ls --format '{{.Name}}' | grep 'lewo-t011' || echo 'no-t011-volume'
docker network ls --format '{{.Name}}' | grep 'lewo-t011' || echo 'no-t011-network'
docker image inspect lewo-isolated-test-stand:local --format '{{.Id}} {{.Config.User}}'
docker image inspect lewo-language-profile-onboarding:local --format '{{.Id}}'
```

The container filter printed no name. Volume and network filters printed
`no-t011-volume` and `no-t011-network`. The env files and HMAC files were
removed with `$work`. `lewo-isolated-test-stand:local` remains
`sha256:de12ba36a4280e54aec2e400bb1219e93d092917a3bf074273ea7f3d2532b72a`
with user `65532:65532`. The production local image id was still
`sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`.
No `docker push` was run.

## Part 2 (T012). Operator steps, closed gates, unresolved issues

Written 2026-11-17. This part is the operator procedure for a later,
separately authorized placement of the isolated stand. T012 did not run it.
No image was pushed. Nothing was deployed. DNS, certificates, and Firebase
Console were left unchanged. `config-cherryserver` was not edited. Production
`lewo.app` and `lewo-prod` were not contacted. Part 1's local image, empty
registry, and cleanup remain the only execution record.

Normative inputs for these steps are
`specs/006-isolated-test-stand/design.md` (isolated data, threat model TM-12
and TM-14, and the closed binding), `deploy/compose.yaml` (loopback
`127.0.0.1:8080:8080`), `deploy/PROXY_BOUNDS.md`, ADR-0006, and
`artifacts/rollout/config-cherryserver-production-handoff.md` as a preparation
description only. That handoff does not authorize an apply.

### VPS port isolation

The operator performs these checks before any later start, and stops if one
of them fails. T012 did not open a host session.

1. Keep the existing public listeners limited to the host reverse proxy on
   ports 80 and 443. PostgreSQL `5432`, OTLP `4317`/`4318`, and the
   application port stay unreachable from off the host. ADR-0006 and the
   production handoff require that those service ports are never public.
   Confirm with a host-local socket listing and an off-host probe. Record
   the listing. A public answer on `5432`, an OTLP port, or the application
   port is a failed check.
2. Leave the production application bind as it already is. In this
   repository `deploy/compose.yaml` publishes `127.0.0.1:8080:8080`. The
   production handoff records `last.international` on `127.0.0.1:4000` and
   forbids a public application port. The isolated stand does not bind
   either of those host ports and does not publish `0.0.0.0`.
3. Give the isolated app its own Docker network and its own volume. Do not
   attach it to the production compose project, and do not mount
   `lewo-language-profile-onboarding_postgres-data`. Part 1 already showed
   that volume name beside a disposable volume and then removed only the
   disposable one.
4. Inside the container the process may keep `LEWO_HTTP_BIND_ADDR=0.0.0.0:8080`
   (`deploy/Containerfile`). On the host, publish that port only as loopback,
   on a port the operator writes into inventory. This part does not assign
   that integer. It must be a port other than 4000 and other than 8080.
5. Set `LEWO_TRUSTED_PROXY_PEER` to the socket peer the host proxy actually
   presents. `deploy/PROXY_BOUNDS.md` and handoff section 7 forbid assuming
   that peer is `127.0.0.1` when the proxy reaches a container through a
   bridge. A mismatch fails closed. The proxy strips inbound `Forwarded`
   and `X-Forwarded-For` and writes one RFC 7239 `Forwarded` element.
6. Keep SSH, the firewall, Grafana, `last.international`, and every existing
   certificate lineage. Do not reuse an existing port, volume, Docker
   subnet, certificate, or app directory (handoff section 1).
7. Point the stand at a new database URL and four new HMAC files, mode
   `0600`, that are not the production paths (design isolated data, TM-12).
   Leave `LEWO_GUIDED_AUTH_COMPOSITION` unset. A present value, including a
   blank, fails closed
   (`backend/crates/account_policy/src/application/document_origin.rs`).
8. If a check would share the production listener, volume, database, HMAC
   path, or a public service port, do not start the stand.

### HTTPS for `test.lewo.app` and rollback

HTTPS steps, still not run:

1. The origin is `https://test.lewo.app`. `www.test.lewo.app` is not an
   application origin and is not a legal source (design). Serve the
   application on `test.lewo.app` only.
2. Issue an independent certificate lineage for `test.lewo.app`. Do not add
   that name to the `lewo.app` certificate or to the `last.international`
   lineage. Use HTTP-only ACME bootstrap. Do not reload a TLS server that
   points at certificate files which are not on disk yet (handoff section 2,
   applied to this origin).
3. Create DNS for `test.lewo.app` only under a separate owner approval.
   This part does not choose an address and does not create a record.
4. Put authorized domain `test.lewo.app` on Firebase project `lewo-test`
   only. Adding `test.lewo.app` to `lewo-prod` is outside the design and is
   not required. This part did not open Firebase Console.
5. A later image is a new immutable pullable reference
   `registry/name@sha256:<64 lowercase hex>`, built with
   `VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test`,
   `VITE_FIREBASE_PROJECT_ID=lewo-test`, the `lewo-test` auth domain, and
   the `lewo-test` app id. Supply `VITE_FIREBASE_API_KEY` only through a
   protected build environment. Do not build on the VPS. Part 1's tag
   `lewo-isolated-test-stand:local`
   (`sha256:de12ba36a4280e54aec2e400bb1219e93d092917a3bf074273ea7f3d2532b72a`)
   has no registry host in `RepoDigests`. It is not that reference. Do not
   push it. Handoff section 3 keeps deployment disabled until a pullable
   digest exists.
6. Start the process only with the isolated pair: context `lewo-test`,
   project id `lewo-test`, and issuer
   `https://securetoken.google.com/lewo-test` when an issuer URL is set.
   Leave `LEWO_GUIDED_AUTH_COMPOSITION` unset. Any other combination refuses
   to start and does not fall back to `lewo.app` (design closed binding).
   The production process keeps context unset or `lewo-prod` and does not
   receive `lewo-test`.
7. Use the stand's own database and own HMAC files. Mount no
   service-account JSON. Do not enable the k6 or policy-fixture profiles.
   Migrations insert no document row. A later approved-as-test-only insert
   uses the test origin and the design attribution. That insert is not
   production legal approval.
8. When a proxy product is accepted, apply `deploy/PROXY_BOUNDS.md`: body
   ceiling 64 KiB, a finite header cap that still accepts a 16 KiB bearer,
   and finite connection bounds. The server name is `test.lewo.app`.

Rollback steps, still not run. The current tree needs none of them, because
no stand is on a host:

1. Record the isolated digest and the production digest before changing
   either. The production local image recorded in part 1 is
   `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`.
   Leave that digest in place. The isolated tag does not replace it.
2. Remove the `test.lewo.app` proxy server by restoring the previous proxy
   configuration in one switch. Leave `lewo.app`, `www.lewo.app`,
   `last.international`, and Grafana as they were.
3. Stop the isolated app. Do not run `docker compose down -v`. Do not delete
   `lewo-language-profile-onboarding_postgres-data`.
4. Return the isolated app to a previous isolated digest only when that
   digest can still read the isolated database (ADR-0006 reversal). When it
   cannot, pause writes on that isolated database and use a forward fix or
   a reviewed restore of that database alone. Do not restore the isolated
   database over the production database.
5. Remove the isolated loopback publication. Repeat the port check in the
   previous section. The production app's existing bind stays, including
   the `127.0.0.1:8080` publication in `deploy/compose.yaml` when that file
   is the topology in use.
6. Delete stand secret files on the host without printing them. They stay
   out of git, logs, and this record.
7. Write down the result: production digest unchanged, production context
   unset or `lewo-prod`, and no `test.lewo.app` row selected by a
   production-context process.

### Closed production gates

Every gate below stays **closed**. This record is not a pass.

| Gate | Status | Evidence |
| --- | --- | --- |
| Production `lewo.app` / `lewo-prod` configuration | closed | Not changed. The production binding remains the `lewo.app` pattern. |
| Image push | closed | Part 1 ran no `docker push`. `RepoDigests` names no registry host. |
| VPS deployment | closed | Not performed. No host session in this part. |
| `config-cherryserver` | closed | Not edited. |
| DNS for `test.lewo.app` | closed | No record created. |
| TLS certificate for `test.lewo.app` | closed | No issuance. No new lineage rendered. |
| Firebase Console and authorized domains | closed | Console not opened. `test.lewo.app` was not added to `lewo-prod`. |
| Public application, PostgreSQL, or OTLP ports | closed | No host publish. Part 1 `HostConfig.PortBindings` was `{}`. |
| Shared production database or HMAC paths | closed | Part 1 used a disposable volume and mode-`0600` files outside the repo, then removed them. |
| Production legal approval | closed | Part 1 registry counts were zero document rows. Test drafts are not that approval. |
| Email Link, analytics, billing, A/B | closed | Design TM-14. Those surfaces stay off. |
| `www.lewo.app` redirect-only hosting | closed | Not changed. |
| T327 TLS proxy and telemetry-sink acceptance | closed | `artifacts/rollout/ansible-sinks-gate.md` remains pending, gate closed, products unselected. |
| k6 or policy-fixture on a stand deployment | closed | Not included in a host deployment. |

### Unresolved issues

These stay open. This part does not close them and does not invent the
missing owner values.

1. There is no pullable `registry/name@sha256:<64 lowercase hex>` reference.
   Part 1's image is a local engine tag. Deployment stays disabled until a
   reference of that form exists (handoff section 3).
2. The TLS terminator product is unselected in
   `artifacts/rollout/ansible-sinks-gate.md`. The production handoff names
   Nginx as the preparation target for `lewo.app`. This part does not
   reconcile those two documents.
3. The isolated loopback port, Docker subnet, certificate lineage name, and
   `LEWO_TRUSTED_PROXY_PEER` are unassigned. They must stay off `127.0.0.1:8080`,
   `127.0.0.1:4000`, the production volume, and every existing certificate.
4. DNS for `test.lewo.app` has no record and no address from this part.
5. The real `lewo-test` web config (API key, auth domain, app id) and the
   authorized domain were not read from Firebase Console. Part 1's Vite
   values are synthetic client identifiers for the local image.
6. Stand database passwords and the four HMAC files are not in Vault. Part 1
   created disposable local files and removed them.
7. Approved production legal text, controller, and contact remain the closed
   feature 004 gates in `specs/004-registration-account-policy/validation.md`.
   The test drafts do not approve those texts.
8. Placement of the stand on the existing production VPS is not authorized
   here. The port rules apply only after a later owner authorization names
   that host.
9. Numeric connection caps in the production handoff are hypotheses.
   `deploy/PROXY_BOUNDS.md` requires a finite cap and does not set the
   integer.
10. `www.test.lewo.app` remains neither an application origin nor a legal
    source. Email Link, analytics, billing, and A/B remain off.
