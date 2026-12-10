# Isolated test stand Ansible

The test stand on `cherryserver_01` normally deploys after a push to `test`.
[Automatic deployment](../release-runbook.md#обычная-выкладка)

For a manual release, use the role, inventory, and playbooks in
`config-cherryserver` with `--limit cherryserver_01`. The `ansible/` files in
Lewo are integration references.
[Manual deployment](../release-runbook.md#3-обновить-приложение-стенда)

## Manual deployment

1. Keep `lewo_isolated_release_enabled: true` in the `web` inventory group.
   The Certbot skip in both standalone publication phases preserves the
   `test.lewo.app` site while its existing ACME route serves renewals.
   For initial certificate issuance on another host, set the flag to `false`
   until Certbot creates the lineage, then set it to `true`.
2. Run `ansible/playbooks/isolated-directories.yml`, then
   `ansible/playbooks/isolated-release.yml` in `config-cherryserver`. The
   directories tasks read the remote login uid and gid with `id`, copy
   `provision-secrets.sh` from the controller into
   `/srv/apps/lewo-isolated-test/deploy`, and execute that copy. They
   do not check out a repository on the host. Compose files already in
   that directory and existing secret bytes stay in place. The release
   tasks copy `compose-step.sh`, `check-before-app.sh`,
   `direct-health.sh`, and `nginx-reload.sh` into that same directory
   and execute those copies.
3. Provide `LEWO_ISOLATED_IMAGE_DIGEST` (64 lowercase hex characters, no
   `sha256:` prefix) and `LEWO_GHCR_USERNAME` in the operator
   environment. The `web` inventory stores `vault_lewo_test_registry_password`
   in Ansible Vault. Make the password for the configured Vault ID `deploy`
   available to Ansible. The release playbook uses the credential with
   `docker login ghcr.io --password-stdin` in a temporary Docker configuration
   and removes that configuration after the pull attempt.
4. `compose.yaml` mounts PostgreSQL data from the external volume
   `lewo-isolated-test-stand-postgres-data-pg19` and refuses to start
   when it is missing. On a new host, create it once before the first
   release with `sudo docker volume create
   lewo-isolated-test-stand-postgres-data-pg19`. On an existing stand,
   do not recreate it: it holds the stand data restored from
   PostgreSQL 18. A later major upgrade moves the data into a new volume
   by [the PostgreSQL upgrade procedure](../../ansible/postgresql-19-server-upgrade.md).
5. The published file is `/etc/nginx/sites-available/test.lewo.app.conf`.
   It keeps `location ^~ /.well-known/acme-challenge/` on port 80 at
   `/var/www/certbot`, then the shared listeners `443 ssl`, `[::]:443
   ssl`, `443 quic`, and `[::]:443 quic` without a second `reuseport`.
   The only upstream is `127.0.0.1:18080`.

`nginx -t` runs before reload. A failed test does not reload. Missing
`test.lewo.app` certificate files fail before the site is replaced.

The shared TCP connection-rate limit and extended checks stay deferred.
Do not load `test.lewo.app.nft` and do not add a firewall rule.

See [the `config-cherryserver` test stand guide](https://github.com/artem-alekseenko/config-cherryserver/blob/main/docs/lewo-test.md) for the host configuration.

## Rollback

Do not run `docker compose down -v`. Preserve the external
`lewo-isolated-test-stand-postgres-data-pg19` volume and the existing secret
files. Keep HMAC files at `0600`.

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
