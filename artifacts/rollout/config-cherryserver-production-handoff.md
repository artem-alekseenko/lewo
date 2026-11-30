# `config-cherryserver` production preparation handoff

**Target repository:** `/home/artem/projects/my/config-cherryserver`  
**Requirements source (read-only):** `/home/artem/projects/my/lewo`  
**Target origin:** `https://lewo.app`  
**Target host:** existing `cherryserver_01` VPS (`88.216.211.2`)  
**Safety state:** prepare only; deployment remains disabled

## Objective

Prepare safe, idempotent, reviewable Ansible code for Lewo on the existing VPS without
connecting to the host, changing DNS, issuing a real certificate, running `apply`, or
deploying the application. Preserve `last.international`, Grafana, their certificates,
monitoring, SSH, and firewall behavior.

The finished preparation MUST default to `lewo_deployment_enabled: false` and require a
separate explicit approval for check mode and another explicit approval for production
apply.

## Fixed release inputs

- Canonical application domain: `lewo.app`; `www.lewo.app` is certificate-covered
  redirect-only and must never serve the application.
- Firebase project: `lewo-prod`.
- Firebase Authentication for v1: Google and email/password; Email Link remains disabled.
- Immutable production web-image build inputs:
  `VITE_FIREBASE_AUTH_DOMAIN=lewo-prod.firebaseapp.com`,
  `VITE_FIREBASE_PROJECT_ID=lewo-prod`, and
  `VITE_FIREBASE_APP_ID=1:569797844105:web:09fdc6b7ca899c3b22ba58`.
  Supply `VITE_FIREBASE_API_KEY` through the protected image-build environment; do not
  commit its value to the repository or render it at container runtime.
- Initial product mode: guided-only; experiment remains draft/inactive.
- Approved catalogue: version `1`, digest
  `600bd8935c75057b72be7cc41d62a959018cf3a2a1f9d0f42e0d350cc7fc9d08`.
- One application replica.
- PostgreSQL `18.4`.
- Production must not include the k6/policy synthetic fixture.
- Application verifies Firebase JWTs through public certificates and project ID; do not
  mount a Firebase service-account JSON into the application container.

## Inspect before editing

In `config-cherryserver`:

- `ansible/playbooks/site.yml`
- `ansible/inventory/production/hosts.yml`
- `ansible/inventory/production/group_vars/web/main.yml`
- `ansible/inventory/production/group_vars/web/versions.yml`
- `ansible/roles/nginx/**`
- `ansible/roles/certbot/**`
- `ansible/roles/monitoring/**`
- `.github/workflows/ansible-*.yml`

In Lewo:

- `deploy/PROXY_BOUNDS.md`
- `artifacts/rollout/ansible-sinks-gate.md`
- `artifacts/rollout/catalogue-gate.md`
- `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md`
- `specs/001-language-profile-onboarding/adrs/0006-single-vps-container-and-observability-boundary.md`
- `deploy/compose.yaml`, `deploy/compose.recovery.yaml`, `deploy/Containerfile`
- `deploy/otel/otel-collector.yaml`
- `deploy/scripts/smoke-local.sh`, `deploy/scripts/restore-test.sh`
- `backend/crates/api_runtime/src/config/settings.rs`
- `backend/crates/api_runtime/src/http/health.rs`

Before editing, inspect both worktrees and preserve unrelated changes. Never read or
print decrypted values from the existing vault.

## Known gaps in the current infrastructure repository

- Nginx is effectively single-site and currently proxies `last.international` to
  `127.0.0.1:4000`.
- Certbot owns one certificate lineage for `last.international`; Lewo needs an independent
  certificate.
- The current proxy forwards `X-Forwarded-For` and does not implement Lewo's exact
  one-hop RFC 7239 `Forwarded` trust boundary or finite request/connection bounds.
- Monitoring checks `/healthz`; Lewo exposes `/live` and `/ready`.
- Prometheus and Grafana exist, but no production log store, trace store, or production
  OTEL pipeline exists.
- There is no Lewo application role, PostgreSQL backup/restore drill, immutable release,
  or rollback workflow.
- Lewo CI currently records a local image id, not a pullable registry manifest reference.
  The deployment must therefore remain disabled until a reference of the form
  `registry/name@sha256:<64 lowercase hex>` is available.
- The existing CSP is not sufficient for Firebase Authentication.

## Required implementation

### 1. Preserve existing services

Make Nginx/Certbot/application configuration multi-site or add a separate Lewo role.
Add regression assertions proving that rendered configuration still contains and routes:

- `last.international` to its current upstream;
- `grafana.last.international`;
- all existing certificate lineages and monitoring jobs.

Do not repurpose an existing port, volume, Docker subnet, certificate, or app directory.

### 2. Independent TLS certificate

Support a list of independent certificate definitions or an equivalent safe mechanism.
Keep the current `last.international` lineage unchanged and define a separate
`cert-name=lewo.app` lineage.

Support HTTP-only ACME bootstrap. Do not render/reload a Lewo TLS server that references
certificate files which do not yet exist. Do not add `lewo.app` to the existing SAN
certificate.

### 3. Immutable image contract

Add an inventory variable such as:

```yaml
lewo_deployment_enabled: false
lewo_app_image: "registry/name@sha256:<digest>"
```

Reject mutable tags such as `latest` and `main`. Do not build on the VPS or copy source
code there. Preparation/render must work while disabled; an enabled release without a
valid pullable digest must fail with a bounded actionable error.

### 4. Lewo application role and Compose

Create an isolated role (for example `lewo_app`) owning `/srv/apps/lewo`, production
Compose, systemd/Compose lifecycle, persistent PostgreSQL storage, release metadata, and
rollback metadata.

The production topology must include:

1. PostgreSQL 18.4 pinned immutably;
2. an explicit one-shot migration job;
3. explicit creation/use of schema-separated LOGIN roles;
4. an explicit one-shot catalogue importer;
5. one app container serving both the Vue build and API;
6. a production OpenTelemetry Collector;
7. a private Docker network.

Order: PostgreSQL healthy → migrate → login roles → catalogue import → app. Migrations
must not run implicitly on ordinary app startup.

Do not include k6, policy fixtures, local recovery profiles, or the debug OTEL exporter.
The app container runs as `65532:65532`, with read-only root filesystem, `/tmp` tmpfs,
read-only secret mounts, and no public container port. PostgreSQL, OTLP, and the app port
must never bind publicly.

### 5. Runtime configuration

Render at least:

- `LEWO_FIREBASE_PROJECT_ID=lewo-prod`;
- the actually observed/deterministic Nginx socket peer in `LEWO_TRUSTED_PROXY_PEER`;
- `LEWO_OTEL_OTLP_ENDPOINT`;
- schema-separated database URLs;
- a least-privilege `LEWO_DATABASE_ACCOUNT_POLICY_URL` for the application runtime;
- four independent purpose-separated HMAC file paths;
- `LEWO_DATABASE_MAX_CONNECTIONS=25`.

Do not render an account-policy admin database URL into the application container. Beta
dates, access modes, legal-document versions, and account entitlements are business
state owned by the `account_policy` schema; they are not Ansible variables, Compose
environment values, or release metadata.

Define lifecycle values once in inventory and use the same source for app, stores, and
backup policy:

- application logs 60 days;
- traces 14 days;
- onboarding analytics 90 days;
- security audit 365 days;
- active-store deletion 30 days;
- backup deletion no later than 90 days;
- deleted-identity non-rebinding 180 days;
- prior contract support 180 days;
- ScreenDocument cache 24 hours;
- operation validity 7 days.

### 6. Secrets

Store secret values only in Ansible Vault or GitHub production environment secrets. All
secret-rendering tasks use `no_log: true` and modes `0600` or `0640` with minimal group
access. Never leak values through build args, image layers, Git, Compose-render output,
CI/apply logs, or debugging.

Prepare a name-only manifest for:

- PostgreSQL migration and module runtime passwords;
- catalogue publisher password;
- four independent 32–64 byte HMAC secrets;
- registry credentials, if private;
- object-storage credentials;
- an independent backup encryption key;
- Grafana/basic-auth secrets;
- alert destination credentials.

Firebase Web Config is intentionally client-visible but must be bound at immutable image
build time, not rewritten by Ansible after the build. The current v1 Auth client does not
use `storageBucket`, `messagingSenderId`, or `measurementId`; do not initialize Firebase
Storage, Messaging, or Analytics merely because those optional values appear in the
Firebase Console snippet.

### 7. Nginx contract for `lewo.app`

Nginx is the chosen TLS reverse proxy and only public listener. It must:

- remove inbound `Forwarded` and `X-Forwarded-For` authority;
- create exactly one valid RFC 7239 `Forwarded` element containing one client `for=`;
- correctly encode IPv4 and quoted/bracketed IPv6;
- forward the required host/proto values without trusting caller-supplied authority;
- set `client_max_body_size 64k` exactly;
- accept a bearer header of at least 16 KiB while maintaining a finite total header cap;
- preserve ScreenDocument responses up to 256 KiB;
- configure finite header/body/keepalive/send/proxy timeouts compatible with the
  two-second product SLO;
- configure finite global, per-client, connection-rate, and upstream concurrency limits.

Keep limits in inventory and document their justification against 25 concurrent sessions.
The values `256` public connections, `32` per client, `64` upstream, `30s` keepalive,
`10s` header/body, `5s` proxy connect, and `15s` proxy read/send are starting hypotheses,
not approved facts. Connection rate needs a separate tested value.

Do not assume the trusted socket peer is `127.0.0.1`: host Nginx reaching a Docker
container may appear as a bridge gateway. Make network topology deterministic or record
the observed peer; fail closed on mismatch.

### 8. Firebase-compatible security headers

Create a dedicated minimal CSP and related security headers for `lewo.app`. Inventory
actual endpoints needed by Google and password flows for Firebase project
`lewo-prod`; do not add broad wildcard Google allowlists without evidence. Preserve
OAuth popup/redirect behavior while applying clickjacking and resource policies safely.

For the Google sign-in popup, set `script-src 'self' https://apis.google.com` in the
existing Nginx CSP for `lewo.app`. Firebase Auth loads `/js/api.js` from that origin,
then GAPI loads the `gapi.iframes` module from a separate path on the same origin.
An isolated Chromium check using the deployed policy reproduced the script block.
With `https://apis.google.com` added to `script-src`, both scripts returned HTTP 200
and `gapi.iframes.getContext` became available.

Document as an owner prerequisite that `lewo.app` must be present in Firebase Authorized
domains. Test the final header policy in an actual browser before enforcement.

The canonical application origin remains `https://lewo.app`. Because DNS already has a
`www.lewo.app` CNAME, include `www.lewo.app` in the independent Lewo certificate and
serve only a permanent HTTPS redirect from `www.lewo.app` to the same path/query on
`https://lewo.app`. Do not serve the application on both hosts.

### 9. Health and catalogue readiness

Replace the assumed `/healthz` behavior for Lewo with exact probes:

- `/live` must return 200 and the liveness body;
- `/ready` must return 200 only after configuration, PostgreSQL/migration ledger,
  Firebase signing keys, catalogue, and all HMAC material are ready.

Blackbox checks must not treat redirects as successful health. Add independent `/live`
and `/ready` alerts.

After catalogue import, assert exactly one active catalogue with version and digest from
the fixed inputs. Assert the experiment remains `draft`; do not create an activation
task.

### 10. Production telemetry

Preserve and extend the current Prometheus/Grafana stack. Select and document exact
products. A suitable design to evaluate is:

- JSON stdout → Grafana Alloy → Loki;
- OTLP HTTP/protobuf → pinned OpenTelemetry Collector;
- traces → Tempo;
- metrics → Collector Prometheus endpoint → existing Prometheus;
- Grafana datasources for Prometheus, Loki, and Tempo;
- Loki/Tempo data in S3-compatible object storage with separate scoped credentials.

An equivalent design is acceptable only if the application remains vendor-neutral
(stdout JSON + OTLP), telemetry export failure cannot turn product requests into 5xx,
and no debug exporter remains in production.

Enforce 60-day application-log and 14-day trace retention. Apply fail-closed redaction or
drop rules for bearer tokens, raw external subjects, key/trust material, selected language
values, and raw IP/network addresses. Do not use user, subject, event, operation, session,
assignment, correlation, or trace ids as metric labels.

### 11. Alerts

Wire and prove alerts for:

- every identity mapping conflict;
- five consecutive synchronization failures;
- fallback/error rate above 5% with at least 20 attempts in 24 hours;
- application restart anomaly;
- `/live` or `/ready` down;
- Collector/Loki/Tempo unavailable;
- disk or object-store errors;
- failed or missed backup.

Verify actual exported metric names after OTLP conversion; do not guess them. Reuse the
existing Grafana provisioning and secret alert destination where approved, without
placing sensitive ids in notifications.

### 12. Backup and restore

Implement an encrypted off-host logical `pg_dump` at least every 24 hours using a
PostgreSQL-18.4-compatible client, independent SHA-256 checksum, timestamp, separate
object-store credential, independent encryption key, and server-side deletion no later
than 90 days. Target RPO ≤24h and RTO ≤4h; alert on failure/missed execution.

Provide a quarterly isolated restore drill, compatible with Lewo's
`deploy/scripts/restore-test.sh`: verify checksum before decrypting, restore to a separate
volume/database, validate migration/catalogue/identity/profile/operation and owner
isolation invariants, emit a machine-readable timed report, and remove the isolated test
target without touching production.

Document and test restore/rebuild behavior for the chosen Loki/Tempo destinations.

### 13. Release and rollback

Separate safe preparation/render from explicit release apply. Ordinary `site.yml` must
not accidentally promote a new digest.

Before release: record current/previous digest, pull exact digest, verify container user
and scan/SBOM evidence, check capacity/ports/subnets, take backup, verify migration
compatibility, run one-shot steps, await direct `/live` and `/ready`, atomically enable
public Nginx, then run external smoke tests.

On failure: never delete volumes and never use `docker compose down -v`; restore the
previous digest only if migrations remain backward compatible, otherwise enter
maintenance/write pause for a forward fix or reviewed restore. Restore the prior Nginx
configuration atomically and record the rollback result.

### 14. CI, tests, and documentation

Preserve existing workflows and add:

- locked dependency setup;
- `ansible-lint` and syntax check;
- rendered-template assertions, including preservation of old sites;
- `docker compose config --quiet` with safe placeholder secrets;
- immutable-image assertions and repository secret scan;
- idempotent check-mode expectations.

Add a Lewo production runbook, inventory-variable reference, secret-name manifest,
selected products/versions/digests, proxy-bound table, backup/restore and rollback
runbooks, cost worksheet, and unresolved prerequisite list.

Report changed files, all validation commands/results, what remains disabled, inputs
still required from the owner, and separate future check/apply commands. Do not run those
commands and do not mark any Lewo production gate passed.

## Future production acceptance (not part of preparation)

After a separately authorized deployment, collect evidence that:

- DNS `A lewo.app` resolves to `88.216.211.2`, TLS chain/SAN is valid, and HTTP redirects
  to HTTPS;
- only ports 80/443 are public; PostgreSQL, OTLP, and app ports are unreachable;
- a 65,537-byte request receives 413 at Nginx;
- a 16-KiB bearer reaches the app and is rejected as invalid auth rather than Nginx 431;
- spoofed forwarding headers are replaced;
- `/live` and `/ready` return their exact 200 responses;
- the app runs as 65532, read-only, with one replica;
- catalogue version/digest match and experiment remains draft;
- 60-day log and 14-day trace retention are demonstrable;
- required alert signals, backup, and isolated restore pass;
- VPS + backup + DNS/TLS + telemetry sinks remain at or below USD 100/month.

## Owner inputs required after preparation

1. Create `A lewo.app → 88.216.211.2` only when release timing is approved.
2. Preserve the existing `www.lewo.app` CNAME and configure it as redirect-only with a
   certificate SAN; the canonical origin remains the apex domain.
3. Select a registry and supply a pullable immutable image reference.
4. Add `lewo.app` to Firebase Authentication Authorized domains.
5. Supply the production `VITE_FIREBASE_API_KEY` to the immutable image build through a
   protected build environment. Keep the other fixed Web Config identifiers above bound
   to the same `lewo-prod` project.
6. Select S3-compatible object storage for PostgreSQL backups, Loki, and Tempo.
7. Supply named secrets through Vault/GitHub Environment, never chat.
8. Confirm whether the existing Telegram destination may receive Lewo alerts.
9. Review the prepared diff and separately authorize check mode, then apply.
