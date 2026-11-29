# Isolated test stand Ansible

Copy `roles/lewo_isolated_test`, `playbooks/`, and `integration/` into
config-cherryserver. Apply them there. This repository does not open a
host session.

## Integration

1. Copy the role over `ansible/roles/lewo_isolated_test`.
2. Copy `integration/group_vars.yml` into the web group_vars
   (`lewo_isolated_release_enabled: true`).
3. Paste `integration/certbot-standalone-skip.yml` into both standalone
   publication `when` lists in `ansible/roles/certbot/tasks/main.yml`
   (HTTP bootstrap and TLS presentation). Leave the existing `lewo.app`
   exclusion in place. Do not clear `publish_standalone_tls`: that flag
   still publishes the placeholder when this release is disabled. The
   skip is what stops certificate automation from writing the `503` site
   back over `test.lewo.app` while the release flag is true.
4. Run `playbooks/isolated-directories.yml`, then
   `playbooks/isolated-release.yml`, against the config-cherryserver
   inventory group `web` over SSH, after certbot on that host. The
   directories tasks read the remote login uid and gid with `id`, copy
   `provision-secrets.sh` from the controller into
   `/srv/apps/lewo-isolated-test/deploy`, and execute that copy. They
   do not check out a repository on the host. Compose files already in
   that directory and existing secret bytes stay in place. The release
   tasks copy `compose-step.sh`, `check-before-app.sh`,
   `direct-health.sh`, and `nginx-reload.sh` into that same directory
   and execute those copies.
5. Provide `LEWO_ISOLATED_IMAGE_DIGEST` (64 lowercase hex characters, no
   `sha256:` prefix) and `LEWO_GHCR_USERNAME` in the operator
   environment. Define `vault_lewo_test_registry_password` in the
   config-cherryserver inventory for group `web`, and encrypt that
   variable with Ansible Vault. Do not put the password in this
   repository or in `integration/group_vars.yml`. Apply the playbook
   with the Vault password available to Ansible (`--ask-vault-pass` or
   a vault password file kept outside the repository). The release task
   passes `vault_lewo_test_registry_password` to `docker login ghcr.io
   --password-stdin`. The password is not written under
   `/srv/apps/lewo-isolated-test/secrets`. An empty or missing password
   stops the release before login.
6. `compose.yaml` mounts PostgreSQL data from the external volume
   `lewo-isolated-test-stand-postgres-data-pg19` and refuses to start
   when it is missing. On a new host, create it once before the first
   release with `sudo docker volume create
   lewo-isolated-test-stand-postgres-data-pg19`. On an existing stand,
   do not recreate it: it holds the stand data restored from
   PostgreSQL 18. A later major upgrade moves the data into a new volume
   by [the PostgreSQL upgrade procedure](../../ansible/postgresql-19-server-upgrade.md).
7. The published file is `/etc/nginx/sites-available/test.lewo.app.conf`.
   It keeps `location ^~ /.well-known/acme-challenge/` on port 80 at
   `/var/www/certbot`, then the shared listeners `443 ssl`, `[::]:443
   ssl`, `443 quic`, and `[::]:443 quic` without a second `reuseport`.
   The only upstream is `127.0.0.1:18080`.

`nginx -t` runs before reload. A failed test does not reload. Missing
`test.lewo.app` certificate files fail before the site is replaced.

The shared TCP connection-rate limit and extended checks stay deferred.
Do not load `test.lewo.app.nft` and do not add a firewall rule.

## Rollback

Do not run `docker compose down -v`. Do not delete
`lewo-language-profile-onboarding_postgres-data`. Leave the isolated
volume and the secret files. Do not chmod the HMAC files off `0600`.

Before changing an image, record the isolated digest being replaced and
confirm the production digest is untouched.

If nginx was not reloaded: `docker compose stop app` from
`/srv/apps/lewo-isolated-test/deploy/isolated-test`. Leave the volume.

If nginx was reloaded:

1. Restore `/srv/apps/lewo-isolated-test/deploy/nginx-rollback/test.lewo.app.conf`
   to `/etc/nginx/sites-available/test.lewo.app.conf`. That copy is the
   site from immediately before the attempt. Run `nginx -t`.
   Reload only when the test exits 0. If the test fails, do not reload.
2. Stop the isolated `app`. Leave the volume.
3. Return the app to the previous isolated digest only when that digest
   can still read this volume. Otherwise pause writes on this database
   and use a forward fix. Do not restore this database over production.
4. Repeat `http://127.0.0.1:18080/live` and `/ready` with redirects
   disabled before publishing nginx again. The only isolated host
   publication is `127.0.0.1:18080`.

Setting `lewo_isolated_release_enabled` back to false lets the existing
certificate role publish its standalone site again. Do that only as part
of the nginx restore above, and still run `nginx -t` before reload.
