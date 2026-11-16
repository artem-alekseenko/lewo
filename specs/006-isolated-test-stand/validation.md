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
