# Isolated test-stand deployment

Status: T013 design, corrected by T020 so HMAC files stay mode `0600`.
This document is the implementation contract for a separate non-production
deployment of the existing Compose topology. It does not deploy, push an
image, edit `config-cherryserver`, open Firebase Console, or create DNS.
T014–T019 add the Compose file, nginx template, secret and startup
automation, local tests, and runbook. This design does not add those files.
T020 changes only the HMAC ownership and mode rules below.

Normative inputs are `specs/006-isolated-test-stand/design.md` (closed
binding, isolated data, TM-12, TM-14), `specs/006-isolated-test-stand/validation.md`
part 2, `deploy/compose.yaml`, `deploy/postgres/grant-local-logins.sh`,
`deploy/PROXY_BOUNDS.md`, and
`artifacts/rollout/config-cherryserver-production-handoff.md` as a preparation
description only. That handoff does not authorize an apply. Production
`lewo.app` / `lewo-prod` stays the configuration those processes already use.

The origin repository remote is `git@github.com:artem-alekseenko/lewo.git`.
The private GHCR package below uses that owner. This design does not publish
the package.

## Fixed isolated resources

These names are the isolated stand. A deployment that uses any other volume,
network, host port, or image reference for this stand is not this design.

| Resource | Isolated value | Production value this must not reuse |
| --- | --- | --- |
| Compose project | `lewo-isolated-test-stand` | `lewo-language-profile-onboarding` |
| PostgreSQL volume | `lewo-isolated-test-stand-postgres-data` mounted at `/var/lib/postgresql` | `lewo-language-profile-onboarding_postgres-data` |
| Docker network | `lewo-isolated-test-stand`, bridge, subnet `172.31.206.0/24`, gateway `172.31.206.1` | the production project's `lewo` network, and any already allocated subnet |
| App host publish | `127.0.0.1:18080:8080` only | `127.0.0.1:8080:8080`, `127.0.0.1:4000`, and any `0.0.0.0` publish |
| Trusted proxy peer | `172.31.206.1` | `127.0.0.1`, and the production peer |
| Image | `ghcr.io/artem-alekseenko/lewo-isolated-test-stand@sha256:` plus 64 lowercase hex digits | local tags, `latest`, `main`, and the production image |
| App directory | `/srv/apps/lewo-isolated-test` | `/srv/apps/lewo` |
| Secret directory | `/srv/apps/lewo-isolated-test/secrets` mode `0700`, operator-owned, no named ACL | any path under `/srv/apps/lewo` or inside this git repository |
| HMAC key directory | `/srv/apps/lewo-isolated-test/secrets/keys`, owner `65532:65532`, mode `0700`, no named ACL | the parent secret directory as a mount, mode `0710`, and any production key path |
| HMAC files | the four names in the secret section, owner `65532:65532`, mode `0600`, no named ACL | mode `0640` or `0644`, a named ACL, and any production key path |
| Public name | `test.lewo.app` | `lewo.app`, `www.lewo.app`, `last.international` |
| Certificate lineage | `test.lewo.app` | `lewo.app`, `last.international` |

Inside the container the process keeps `LEWO_HTTP_BIND_ADDR=0.0.0.0:8080`,
which is the Containerfile setting. The host publication is the isolation
boundary. PostgreSQL `5432` and collector `4318` stay on the isolated network
with `expose` only. They have no `ports:` entry.

The subnet is fixed so the bridge gateway is the trusted peer. Docker's
published-port path presents that gateway, not `127.0.0.1`, as the socket
peer inside the container (`deploy/PROXY_BOUNDS.md`, handoff section 7).
There is no second subnet and no runtime rewrite of `LEWO_TRUSTED_PROXY_PEER`.
If `172.31.206.0/24` is already allocated, or a probe from the isolated
network shows a different peer, the stand does not start.

`LEWO_ISOLATED_IMAGE_DIGEST` is exactly 64 lowercase hex digits and does not
include the `sha256:` prefix. The only image reference is:

```text
ghcr.io/artem-alekseenko/lewo-isolated-test-stand@sha256:${LEWO_ISOLATED_IMAGE_DIGEST}
```

Unset, empty, uppercase, a tag, or a missing `ghcr.io` host fails closed.
The package is private. A mutable tag (`latest`, `main`, `:local`) is not a
reference. Part 1's local tag `lewo-isolated-test-stand:local` and its engine
id `sha256:de12ba36a4280e54aec2e400bb1219e93d092917a3bf074273ea7f3d2532b72a`
have no GHCR `RepoDigests` entry. They are not this reference. The production
local id `sha256:10a35ca109ef0e93514c0d5780e1204f3417afd14c4e96252defbabc8daf58e3`
is not this reference. No task in this feature pushes an image. Deployment
stays unable to pull until a separate operator action has published that
private digest. After pull, `RepoDigests` must contain the same
`ghcr.io/artem-alekseenko/lewo-isolated-test-stand@sha256:` reference. A
locally built tag does not satisfy that check.

The image is built off the VPS, with no database URL and no HMAC material in
build-args, using the isolated Vite pair:
`VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test`,
`VITE_FIREBASE_PROJECT_ID=lewo-test`, the `lewo-test` auth domain, and the
`lewo-test` app id. `VITE_FIREBASE_API_KEY` is supplied only by the protected
build environment. This design does not record those client values. Part 1's
synthetic Vite values are not the owner-supplied `lewo-test` web config.

The isolated Compose file has no `build:` key. It does not include
`deploy/compose.recovery.yaml`. It does not use the root `compose.yaml`
build entry.

## Service map

Every service below is the existing `deploy/compose.yaml` service, moved onto
the isolated project, volume, network, and GHCR digest. Pins that stay the
same are the PostgreSQL image
`postgres:18.4@sha256:3a82e1f56c8f0f5616a11103ac3d47e632c3938698946a7ad26da0df1334744a`
and the collector image
`otel/opentelemetry-collector:0.158.0@sha256:5b97e6e3550ec6e48a71dba6f6304d349a293af8df4ee1f51da67be94fce2ecd`.
App, migrate, and catalogue-import use the one GHCR digest, run as
`65532:65532`, with a read-only root and `/tmp` tmpfs. The app user reads
HMAC files because those host files are owned by `65532:65532` at mode
`0600`. The operator account is not UID `65532`. The collector stays
`10001:10001`, read-only, with the reviewed
`deploy/otel/otel-collector.yaml` mounted read-only. That file's debug
exporter is the existing local sink. It is not a production monitoring
destination, and it does not accept the T327 sink gate. The collector port
is not published.

| Existing service | Isolated disposition |
| --- | --- |
| `postgres` | Included. Own named volume and network. No host port. `POSTGRES_USER=lewo_migrate`, `POSTGRES_DB=lewo`. The database name `lewo` is the in-instance name from the existing file. It is not the production database. |
| `otel-collector` | Included on the isolated network only. No host port. `LEWO_OTEL_OTLP_ENDPOINT=http://otel-collector:4318` for the app. |
| `migrate` | Included one-shot. Entrypoint `/app/migrate`. Receives only `LEWO_DATABASE_MIGRATION_URL`. |
| `login-roles` | Included one-shot. Same `deploy/postgres/grant-local-logins.sh`. Runs after migrate. |
| `catalogue-import` | Included one-shot. Entrypoint `/app/import_catalogue`. Receives only `LEWO_DATABASE_CATALOGUE_PUBLISH_URL`. |
| `app` | Included. One replica. The only host publication is `127.0.0.1:18080:8080`. |
| `account-policy-admin` | Not in the default startup. The admin LOGIN role is still created. The admin URL is not rendered into `app`. |
| `k6` | Absent. No `load` profile. |
| `policy-fixture` | Absent. No `load` profile. |
| `restore-test` | Absent. No `recovery` profile and no recovery include. |

`account-policy-admin` stays out of ordered startup because the default stand
does not need a shell into the admin role. A later explicit one-shot, if the
operator runs one, uses the same GHCR digest, the isolated binding, and
`LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL` only. It is not a second image and
it is not started by the startup order below.

The in-instance database name stays `lewo` so the existing grant script's
`GRANT CONNECT ON DATABASE` against `current_database()` keeps working.
Isolation is the volume, the network, and the passwords, not a renamed
database.

## Login roles

Capability roles stay `NOLOGIN` and are created only by `/app/migrate`
(`backend/migrations/_roles/4001_schema_roles.sql`,
`backend/migrations/_roles/4002_catalogue_publisher_role.sql`, and the
account-policy migration). `login-roles` then creates the same LOGIN members
as `deploy/postgres/grant-local-logins.sh`. Role names match that script.
Passwords are new isolated values. They are not copied from production and
they are not reused across roles.

| LOGIN role | Member of | Environment variable | Receives the URL |
| --- | --- | --- | --- |
| `lewo_migrate` | PostgreSQL bootstrap user, not a capability member | `LEWO_POSTGRES_PASSWORD` in `LEWO_DATABASE_MIGRATION_URL` | `migrate` only |
| `lewo_identity_access_login` | `lewo_identity_access` | `LEWO_IDENTITY_ACCESS_PASSWORD` | `app` only |
| `lewo_language_profile_login` | `lewo_language_profile` | `LEWO_LANGUAGE_PROFILE_PASSWORD` | `app` only |
| `lewo_onboarding_login` | `lewo_onboarding` | `LEWO_ONBOARDING_PASSWORD` | `app` only |
| `lewo_catalogue_publisher_login` | `lewo_catalogue_publisher` | `LEWO_CATALOGUE_PUBLISH_PASSWORD` | `catalogue-import` only |
| `lewo_account_policy_runtime_login` | `lewo_account_policy_runtime` | `LEWO_ACCOUNT_POLICY_PASSWORD` | `app` only, as `LEWO_DATABASE_ACCOUNT_POLICY_URL` |
| `lewo_account_policy_admin_login` | `lewo_account_policy_admin` | `LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD` | not the `app` service |

URL host is the Compose service name `postgres` on the isolated network,
port `5432`, database `lewo`. Passwords interpolated into URLs are URL-safe
hex. The grant script creates a LOGIN role only when that name is absent and
does not print the password. A rerun does not issue `ALTER ROLE ... PASSWORD`.
If the role already exists and the mounted password no longer matches it,
startup fails closed. The operator does not "fix" that by pointing the URL
at another database.

`app` also sets `LEWO_DATABASE_MAX_CONNECTIONS=25`. It does not receive
`LEWO_DATABASE_MIGRATION_URL`, `LEWO_DATABASE_CATALOGUE_PUBLISH_URL`, or
`LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL`.

## Runtime binding

`app` sets all of the following, and no request field can replace them:

- `LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test`
- `LEWO_FIREBASE_PROJECT_ID=lewo-test`
- `LEWO_FIREBASE_ISSUER_URL=https://securetoken.google.com/lewo-test`
- `LEWO_TRUSTED_PROXY_PEER=172.31.206.1`
- `LEWO_STATIC_ASSETS_ROOT=/var/lewo/web/dist`
- the four HMAC paths under `/run/lewo/keys/` named in the secret section

`LEWO_GUIDED_AUTH_COMPOSITION` is absent from every service. An empty or
whitespace value is still present and fails closed. The certificate URL is
the process default, the fixed Google endpoint. No service-account JSON is
mounted. Emulator tokens and custom tokens stay rejected.

Unset `LEWO_DOCUMENT_ORIGIN_CONTEXT` would boot the production document
origin against this database. The isolated `app` service therefore sets the
variable. It does not fall back to `lewo.app`.

## Secret provisioning

Secret files live only under `/srv/apps/lewo-isolated-test/secrets`. The
directory is mode `0700` and is owned by the operator account that starts
Compose. It has no named-user ACL, no named-group ACL, and no default ACL.
Nothing in this tree is committed. Logs, Compose config output, and reports
do not print file contents.

That operator is a normal account. It is not UID `65532`, and the stand
does not require it to be. Docker user-namespace remapping is not used:
container UID `65532` is host UID `65532`. A daemon `userns-remap`, rootless
Docker, or any other user namespace fails closed, because HMAC ownership
below is host UID `65532`. The app process stays `65532:65532`. It is not
started as root so that it can read its keys.

Database passwords, one URL-safe hex value each (`openssl rand -hex 24`,
48 hex characters), stay in the parent secret directory as mode-`0600` env
files. Compose reads them on the host as the operator. They are not
bind-mounted. Each file is owned by that operator and has no named-user and
no named-group ACL. An ACL that lets UID `65532` read a password file fails
closed. A chown of a password file to `65532` fails closed for the same
reason. The HMAC ownership step does not manage password files.

- `LEWO_POSTGRES_PASSWORD` for `lewo_migrate`
- `LEWO_IDENTITY_ACCESS_PASSWORD`
- `LEWO_LANGUAGE_PROFILE_PASSWORD`
- `LEWO_ONBOARDING_PASSWORD`
- `LEWO_CATALOGUE_PUBLISH_PASSWORD`
- `LEWO_ACCOUNT_POLICY_PASSWORD`
- `LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD`

HMAC files, exactly 32 bytes each (`HMAC_SECRET_MIN_BYTES`), live only in
`LEWO_KEY_MATERIAL_DIR`, which is exactly
`/srv/apps/lewo-isolated-test/secrets/keys`:

- `deleted-identity.hmac`
- `operation-digest.hmac`
- `event-digest.hmac`
- `timing-anchor.hmac`

Compose mounts that directory read-only at `/run/lewo/keys`. It does not
mount the parent secret directory. The parent holds the password env files,
and mounting it would put those names on the container filesystem. The app
and a later admin one-shot run as `65532:65532` and are the only consumers
of this mount. `migrate`, `login-roles`, `catalogue-import`, `postgres`,
and `otel-collector` do not receive the mount.

`validation.md` part 2 requires these four HMAC files to be mode `0600`.
The container reads them because it owns them, which keeps that mode. The
key directory and the four files are owned by numeric `65532:65532`. The
directory is mode `0700`. Each file is mode `0600`. There is no named-user
ACL, no named-group ACL, and no default ACL. `stat` reports those bits
directly. It is not an ACL mask. Other users, including the operator group,
cannot read the bytes. `chmod 0644` fails the stand because it grants other
read. `chmod 0640` fails the stand because it grants group read and is the
mode a named-user ACL mask would record. Owner UID `65532` covers both the
app and the later admin one-shot. No other UID is granted access. The
read-only mount is a second barrier: mode `0600` grants write only to that
owner, and the mount still rejects a write.

A named-user ACL is not used. On Linux, `user:65532:r--` stores its mask in
the group permission bits, so `stat` reports mode `0640` while `group::`
stays `---`. That is a broader recorded mode than part 2's `0600`.
`chmod 0600` after `setfacl` then clears the effective named-user rights,
so the file matches `0600` and the container cannot read it. The
`deploy/k6-fixture/README.md` sequence (mode `0600`, then `setfacl`) is not
applied to these HMAC files or to the key directory. Password env files
stay at `stat` mode `0600` with no ACL because the container never opens
them.

`getfacl -n -c` on the key directory is exactly these three lines:

```text
user::rwx
group::---
other::---
```

`getfacl -n -c` on each HMAC file is exactly these three lines:

```text
user::rw-
group::---
other::---
```

Any other line, including `user:65532:`, a named `group:` entry, `mask::`,
or `default:`, fails the check. `stat` owner and group are both `65532`.
Startup verifies this with `stat` and `getfacl -n -c` before `app` starts.
That verification is the mechanism: ownership and mode `0600`, not an ACL.

The operator account cannot chown to `65532` and cannot read a mode-`0600`
file owned by `65532`. A privileged host step running as root does that
chown and the rerun read. The step is not the `app` service, not a
privileged container, and not a setuid helper. The invoking operator is the
account that starts Compose. When this step runs as root, that identity is
the calling account, such as `SUDO_UID`, not UID 0. If the calling account
cannot be determined, the step fails closed. It does not chown the parent
secret directory or a password file to root or to `65532`. Before it
creates, chowns, chmods, or reads, it resolves the realpath and requires
the path to stay under `/srv/apps/lewo-isolated-test/secrets`. It does not
print file contents. It does not copy bytes into the operator home, the
repository, a log, or a file whose mode is broader than `0600`. If root is
unavailable, the step fails closed. It does not fall back to mode `0644`,
to `setfacl`, or to chowning the HMAC files back to the operator so an
unprivileged read can succeed.

First creation runs in that privileged step, and only after the parent
secret directory has passed its checks. A missing key directory is created
as `65532:65532` with `stat` mode `0700` and no ACL. A missing HMAC file is
written as 32 bytes, mode `0600`, owned by `65532:65532`. The step does not
call `setfacl`. `stat` mode after creation is `0600`. If a later check in
the same invocation fails, the step removes only HMAC files it created in
that invocation. It does not delete HMAC files that were already present.

A rerun does not rotate a password or an HMAC. It does not call `setfacl`,
and it does not restore a named ACL. Mode `0600` with no named ACL is the
required state. The conflicting pair, restore `user:65532:r--` and also
refuse to `chmod` the file back to `0600`, is withdrawn. Restoring that
ACL records mode `0640`. Refusing `chmod 0600` then makes part 2's mode
unreachable. There is no ACL to put back.

When every required HMAC file is already a regular file owned by
`65532:65532`, `stat` mode `0600`, with the `getfacl -n -c` text above, and
32 to 64 bytes, the rerun leaves the bytes, the owner, and the mode
unchanged. Root is what reads those bytes. The unprivileged operator is not
expected to open them.

When those bytes are in range but the owner is not `65532:65532`, `stat`
mode is not `0600`, or a named or default ACL is present, the same
privileged rerun fixes metadata only. It removes the named and default ACL,
chowns to `65532:65532`, and sets mode `0600` on each HMAC file and mode
`0700` on the key directory. It still does not rewrite bytes. A missing
ACL is not added. `chmod 0600` on an HMAC file is this repair. `chmod 0640`
and `chmod 0644` are not used to grant the container access.

Creation and rerun fail closed, without writing a partial set into a
rejected directory and without rotating bytes that already exist, when any
of the following is true:

- the secret directory is missing, not absolute, `stat` mode other than
  `0700`, not owned by the invoking operator, or has a named-user,
  named-group, or default ACL;
- the key directory is not absolute, or after the privileged create or
  metadata repair its owner is not `65532:65532`, its `stat` mode is not
  `0700`, or its `getfacl -n -c` output is not the directory text above;
- either directory is `/srv/apps/lewo`, any path under it, the git worktree,
  or a path whose realpath escapes `/srv/apps/lewo-isolated-test/secrets`;
- `LEWO_KEY_MATERIAL_DIR` is not exactly
  `/srv/apps/lewo-isolated-test/secrets/keys`, or the key directory contains
  any name other than the four HMAC files (checked before a new HMAC file
  is written);
- an HMAC file is missing its required owner, mode, or exact `getfacl`
  text, and the privileged step cannot repair that metadata;
- a password env file is inside the key directory, is not `stat` mode
  `0600`, has a named-user or named-group ACL, or is owned by UID `65532`;
- root is unavailable when a create or a metadata repair needs it, or the
  filesystem rejects the chown or mode `0600`;
- `getfacl` is unavailable, so the three-line ownership check cannot be
  verified;
- Docker reports a user namespace (`userns-remap`, rootless, or any other
  remap), so container UID `65532` would not be host UID `65532`;
- a file is empty, a symlink, or not a regular file;
- an HMAC file is shorter than 32 bytes or longer than 64 bytes (those
  bytes are left unchanged; the failure is not a reason to chown the file
  into acceptance);
- a password value is empty, contains a URL-unsafe character, or is reused
  for a second role;
- the GHCR credential would be written into the secret directory, the
  repository, the image, or a Compose env file. Registry login is a separate
  `docker login ghcr.io` outside this directory.

No Firebase API key, registry token, database password, or HMAC byte is
placed in git. The four HMAC files are not the production key paths. Part 1
created disposable files under `/tmp` and removed them. Those files are not
reused. Part 1 recorded HMAC files at mode `0600`. This section keeps that
mode.

## Proxy

The isolated stand's public proxy is a standalone nginx site for
`test.lewo.app` only. Nginx here is the stand's site. It does not select the
production TLS product, and it does not close the T327 gate in
`artifacts/rollout/ansible-sinks-gate.md`. The production handoff's nginx
notes for `lewo.app` stay preparation for that origin. This site does not
edit the `lewo.app`, `www.lewo.app`, `last.international`, or Grafana server
blocks.

`www.test.lewo.app` has no server block. It is not an application origin and
not a legal source.

The site proxies only `http://127.0.0.1:18080`. It does not proxy
`127.0.0.1:8080`, `127.0.0.1:4000`, or any other upstream.

Certificate files are the independent lineage `test.lewo.app`:

- `/etc/letsencrypt/live/test.lewo.app/fullchain.pem`
- `/etc/letsencrypt/live/test.lewo.app/privkey.pem`

This design does not issue a certificate and does not add `test.lewo.app` to
the `lewo.app` or `last.international` lineage. `nginx -t` fails, and the
automation must not reload, when either file is absent.

The site enforces `deploy/PROXY_BOUNDS.md`:

- strip inbound `Forwarded` and `X-Forwarded-For`;
- write exactly one RFC 7239 `Forwarded` element with one client `for=`,
  including an IPv4 address or a quoted IPv6 address;
- `client_max_body_size 64k` (65536 bytes), not larger;
- `large_client_header_buffers 4 32k`, which accepts one 16 KiB bearer plus
  the `Bearer ` prefix and ordinary hop headers, and stays a finite header
  cap rather than a megabyte buffer;
- finite timeouts: `client_header_timeout 10s`, `client_body_timeout 10s`,
  `keepalive_timeout 30s`, `proxy_connect_timeout 5s`,
  `proxy_read_timeout 15s`, `proxy_send_timeout 15s`;
- finite connection caps: 256 accepted connections on this server, 32 per
  client address, 64 upstream connections to the one app replica.

Those integers are the same starting hypotheses the production handoff
records in section 7. They are finite, they are at least the two-second
product target, and they are not T327 acceptance. ScreenDocument responses
at or under 256 KiB are not truncated by an ingress buffer.

A configuration test (`nginx -t`) is required before any reload. A failed
test leaves the previous nginx configuration loaded. Reload is one switch
for this site and does not restart the production server blocks.

## Startup order

Migrations do not run inside the `app` process. The order is the existing
Compose order, then a direct health check, then nginx:

1. Run the production-avoidance checks in the next section. Any failure
   stops the sequence. Nothing is pulled and nginx is not reloaded.
2. `docker login ghcr.io` with the private read credential, without writing
   that credential into the repository or the secret directory. Pull only
   `ghcr.io/artem-alekseenko/lewo-isolated-test-stand@sha256:<digest>`.
   Confirm `RepoDigests` contains that reference and the image user is
   `65532:65532`.
3. Create the isolated network and volume if the avoidance checks passed.
   Do not attach any container to another network.
4. `postgres` healthy (`pg_isready -U lewo_migrate -d lewo`).
5. `migrate` completed successfully (`migrate ok` on stdout; no document
   seed).
6. `login-roles` completed successfully.
7. `catalogue-import` completed successfully.
8. `otel-collector` started. It is not a health gate for product requests.
9. Confirm the host Docker daemon has no user namespace, so the upcoming
   container UID `65532` is host UID `65532`. As root, confirm the key
   directory is owned by `65532:65532`, `stat` mode `0700`, and
   `getfacl -n -c` is the three-line directory text in the secret section.
   Confirm each of the four HMAC files is owned by `65532:65532`, `stat`
   mode `0600`, and `getfacl -n -c` is the three-line file text in the
   secret section. Confirm no password env file is owned by `65532` or
   grants it an ACL. Any mismatch stops the sequence before `app` starts.
   Do not `setfacl`, do not `chmod` an HMAC file to `0640` or `0644`, and
   do not chown the HMAC files to the operator to make the check pass.
   Mode `0600` is required. The operator account is not UID `65532`, so
   this read is the privileged host step, not an unprivileged `stat` of
   the bytes.
10. `app` started. The process runs as `65532:65532` and opens the four
    HMAC paths through the read-only bind. Unreadable key material does not
    publish a listener.
11. Direct health, not through nginx: `http://127.0.0.1:18080/live` and
    `http://127.0.0.1:18080/ready` each return HTTP 200 with redirect
    following disabled. Any other status, including a redirect, stops the
    sequence before nginx changes. HTTP 200 here is the running-process
    confirmation that UID `65532` could read the mounted HMAC files.
12. `nginx -t`, then reload, so `test.lewo.app` proxies `127.0.0.1:18080`.

`k6`, `policy-fixture`, `restore-test`, and `account-policy-admin` are not
steps in this order. Email Link, analytics delivery, billing, and A/B stay
off (design TM-14). The catalogue importer copies the image's embedded
catalogue into the isolated database. That is not a production legal
approval and it is not a connection to the production database.

Approved-as-test-only document rows are not inserted by migrate, by Compose,
or by this startup. The legal registry stays empty until a later operator
insert against this database uses the test origin and the attribution in
`design.md`. That insert is not production legal approval.

## Rollback

Rollback does not use `docker compose down -v` and does not delete
`lewo-language-profile-onboarding_postgres-data`. It does not restore the
isolated database over the production database. It does not change the
production image digest.

Before any change, record the isolated GHCR digest being replaced and
confirm the production digest is untouched.

On failure before step 12, do not reload nginx. Stop the isolated `app`.
Leave the isolated volume and the isolated secret files in place. Do not
add an ACL, chown the HMAC files away from `65532`, or `chmod` them off
`0600`.

On failure after step 12:

1. Restore the previous nginx configuration in one switch, removing only
   the `test.lewo.app` server. Leave `lewo.app`, `www.lewo.app`,
   `last.international`, and Grafana as they were. Run `nginx -t` before
   that reload. If the test fails, do not reload.
2. Stop the isolated `app`. Leave the volume.
3. Return the isolated `app` to the previous isolated GHCR digest only when
   that digest can still read this volume (ADR-0006 reversal). When it
   cannot, pause writes on this isolated database and use a forward fix or
   a reviewed restore of this database alone.
4. Repeat the direct `/live` and `/ready` checks on `127.0.0.1:18080`
   before publishing nginx again.
5. Repeat the port check. The only isolated host publication is
   `127.0.0.1:18080`. Ports `8080` and `4000` stay whatever they already
   were for other services.

Digest rollback keeps the isolated secrets and the isolated volume,
including HMAC ownership `65532:65532` and mode `0600`. A password or HMAC
rotation is not part of rollback, and neither is an ownership change, an
ACL, or a `chmod`. Deleting the secret files is a
separate retirement of the stand, done without printing them, and still
does not delete the production volume. Volume removal is not a rollback
step.

The result to record is: production digest unchanged, production context
unset or `lewo-prod`, the isolated volume still distinct, and no
`test.lewo.app` row selected by a production-context process.

## Checks that avoid production resources

These checks are fail-closed. The stand does not start when one of them
fails. Repository checks read the isolated Compose file and the nginx
template. They do not contact a host, a registry, or Firebase. Operator
checks run only under a later, separate authorization and are specified
here so that authorization has a closed list.

### Repository checks

1. Compose `name` is `lewo-isolated-test-stand`.
2. The only volume `name` is `lewo-isolated-test-stand-postgres-data`.
   The string `lewo-language-profile-onboarding_postgres-data` does not
   appear.
3. The only network `name` is `lewo-isolated-test-stand`, with subnet
   `172.31.206.0/24` and gateway `172.31.206.1`. The network is not
   `external: true`.
4. The only `ports` entry is `127.0.0.1:18080:8080` on `app`. There is no
   `0.0.0.0` publish, no host `5432`, no host `4317`, no host `4318`, no
   host `8080`, and no host `4000`.
5. App, migrate, and catalogue-import use the GHCR digest reference and
   have no `build:` key. The file does not contain
   `lewo-language-profile-onboarding:local` or
   `lewo-isolated-test-stand:local`.
6. `app` sets `LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test`,
   `LEWO_FIREBASE_PROJECT_ID=lewo-test`,
   `LEWO_FIREBASE_ISSUER_URL=https://securetoken.google.com/lewo-test`,
   and `LEWO_TRUSTED_PROXY_PEER=172.31.206.1`.
7. The text `LEWO_GUIDED_AUTH_COMPOSITION` does not appear.
8. The text `LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL` does not appear on
   `app`. `app` does not receive the migration URL or the catalogue URL.
9. The file has no `k6` service, no `policy-fixture` service, no `profiles:`
   key, and no `compose.recovery.yaml` include.
10. No service mounts a service-account JSON or a Firebase credential file.
11. The nginx `server_name` is `test.lewo.app` and the only upstream is
    `127.0.0.1:18080`. The template does not name `lewo.app`,
    `www.lewo.app`, `www.test.lewo.app`, or `last.international` as a
    server. Certificate paths are the `test.lewo.app` lineage.
12. `client_max_body_size` is `64k`. Header buffers are the finite `4 32k`
    setting. The proxy bounds section's timeouts and connection caps are
    present and finite.
13. Secret-provisioning instructions reject `/srv/apps/lewo` and the git
    worktree, and they preserve existing secret bytes on rerun. They keep
    password env files in the parent secret directory, unmounted, owned by
    the operator, at `stat` mode `0600`, with no named ACL and not owned
    by UID `65532`. They require `secrets/keys` to be owned by
    `65532:65532` at `stat` mode `0700`, and each HMAC file to be owned by
    `65532:65532` at `stat` mode `0600`. `getfacl -n -c` on those paths is
    the three-line text in the secret section, with no named user, named
    group, mask, or default entry. They do not `setfacl` those paths, do
    not `chmod` an HMAC file to `0640` or `0644`, and do not chown an HMAC
    file to the operator. They do not require the operator UID to be
    `65532`. Root performs the chown and the rerun read. A rerun does not
    restore a named ACL. Mode `0600` is required.
14. The only HMAC volume source is `LEWO_KEY_MATERIAL_DIR`
    (`/srv/apps/lewo-isolated-test/secrets/keys`), read-only, at
    `/run/lewo/keys`, on `app` and on a later admin one-shot if that
    one-shot is present. No password env file is a volume source. `app`
    `user` is `65532:65532`.

### Operator checks

These are not run by T013 or T020.

1. `docker volume ls` shows the isolated volume as a different name from
   `lewo-language-profile-onboarding_postgres-data`, and no isolated
   container mounts the production volume.
2. `docker network ls` / inspect shows no pre-existing network on
   `172.31.206.0/24` before creation, and the isolated containers are not
   attached to the production project's network.
3. A host socket listing shows listeners on `80` and `443` for the public
   proxy, and shows no public listener on `5432`, `4317`, `4318`, `8080`,
   `4000`, or `18080`. After start, `18080` is bound on `127.0.0.1` only.
4. A connection from the isolated network to the published app port is
   observed as source `172.31.206.1`. Any other peer stops startup. The
   peer is not rewritten to the observation.
5. Pulled `RepoDigests` contains the private GHCR reference. The image
   config has no database URL and no HMAC path.
6. Secret realpath is under `/srv/apps/lewo-isolated-test/secrets` and is
   not a production key directory. `LEWO_KEY_MATERIAL_DIR` realpath is
   `/srv/apps/lewo-isolated-test/secrets/keys`. That directory is owned by
   `65532:65532`, `stat` mode `0700`, and `getfacl -n -c` is the secret
   section's directory text. Each HMAC file is owned by `65532:65532`,
   `stat` mode `0600`, and has no named ACL. `stat` mode `0640` or `0644`
   on an HMAC file is a failure. `stat` mode `0600` is required. Docker
   info shows no user namespace. Password env files are outside that mount,
   stay operator-owned `stat` mode `0600`, and do not grant UID `65532` by
   ACL or by ownership. The operator reads HMAC metadata through the
   privileged host step.
7. `config-cherryserver` is not modified by the stand automation.
8. Production context stays unset or `lewo-prod`. `test.lewo.app` is not
   added to Firebase project `lewo-prod`.

## Out of scope for T013

T013 adds this design only. T020 corrects HMAC ownership and mode `0600`
in this document only. Neither task adds `deploy/isolated-test/`, adds
tests, marks a later task complete, or deploys.
Closed production gates in `validation.md` part 2 stay closed. The real
`lewo-test` web config values, DNS, and the certificate files remain owner
inputs supplied outside this repository. The production TLS product in T327
stays unselected.
