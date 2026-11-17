# Isolated test stand nginx site

Standalone site template: `test.lewo.app.conf`.
New-connection rate: `test.lewo.app.nft`.

This file is preparation for a later operator install. It does not install
the site, load the firewall table, reload nginx, issue a certificate, or
change any other server. The production TLS product remains unselected.

## Include

Include `test.lewo.app.conf` once from the nginx `http` context, for example
from `sites-enabled`. Do not include it inside a `server` block. Do not add
`default_server`. Do not edit any other server block. The only `server_name`
in the template is `test.lewo.app`.

## Listener address

The site listens on one dedicated IPv4 address, port 443. The shipped
address `192.0.2.1` is an RFC 5737 documentation stand-in. It is not a
public destination. Before publication, replace it with the same dedicated
address in both `test.lewo.app.conf` and `test.lewo.app.nft`.

Do not use `0.0.0.0`. Do not use the production address `88.216.211.2`.
Do not listen on a socket that already accepts `lewo.app`, `www.lewo.app`,
`last.international`, or Grafana. A new-connection limit is applied to the
handshake before the server name is known, so it cannot be scoped to one
name on a shared socket. Assign the dedicated address on the host before
loading nginx. `nginx -t` binds that address and fails when it is not
assigned. That failure means do not reload.

## Certificate

The template uses the existing independent certificate lineage and does not
create one:

- `/etc/letsencrypt/live/test.lewo.app/fullchain.pem`
- `/etc/letsencrypt/live/test.lewo.app/privkey.pem`

`nginx -t` fails when either file is absent. That failure is a reason not
to reload.

## Upstream

The site proxies only `http://127.0.0.1:18080`, the isolated stand's
loopback publication. It does not proxy any other port. An IPv6 client
address is still written as a quoted `for=` value.

Inbound `Forwarded` and `X-Forwarded-For` are replaced. The proxy writes one
`Forwarded` element: an IPv4 `for=` address, or a quoted IPv6 `for=` address,
plus `proto=https` and `host=test.lewo.app`. Body size is `64k`. Header
buffers are `4 32k`. Timeouts are finite and at least two seconds. After a
request header block is complete, connection caps are 256 on this server,
32 per client address, and 64 upstream connections to the one app replica.

`limit_conn` does not count a connection until those headers are complete.
A connection that sends no request, or that closes before the header block
is complete, is not counted by `limit_conn`. It is not inside the 256 cap.

The finite new-connection rate is the host firewall table
`inet lewo_isolated_test`, in front of this listener only. It matches
`ct state new` on the dedicated address, TCP port 443, and drops the excess.
That match is the handshake SYN, so a connection that sends no request
still consumes it. The rate is `2/second` with burst `256`: 120 new
connections per minute, the pre-authentication restart burst in ADR-0004
that `deploy/PROXY_BOUNDS.md` covers with a proxy connection limit. The
burst equals the accepted-connection cap, so one fill of that cap is
allowed and further new connections follow the rate. This is the isolated
stand's configured rate for `test.lewo.app`. It does not accept a
production connection rate. Leave the rate rule in `test.lewo.app.nft`.
Do not replace it with an HTTP `limit_req`.

## Test, then reload

Do this before every reload, including the reload that publishes this site
and the reload that removes it. Stop at the first command that fails. Do
not reload when any command fails.

1. Confirm the dedicated address is not a documentation address, not
   `0.0.0.0`, and not `88.216.211.2`, and that it is assigned on the host:

```sh
sh deploy/isolated-test/nginx/verify-new-connection-rate.sh --ready-to-publish
```

2. Check the firewall file, then load that table only:

```sh
nft -c -f deploy/isolated-test/nginx/test.lewo.app.nft
nft -f deploy/isolated-test/nginx/test.lewo.app.nft
sh deploy/isolated-test/nginx/verify-new-connection-rate.sh --ready-to-publish --loaded
```

3. Test the nginx configuration:

```sh
nginx -t
```

4. Reload only when every command above exited 0:

```sh
nginx -s reload
```

If the firewall verification fails, do not reload. If `nginx -t` fails, do
not reload. One reload switches this site and leaves the previously loaded
configuration in place when the test fails.

## Remove this site

1. Disable only `test.lewo.app.conf`.
2. Run `nginx -t`.
3. Reload only when the test exits 0. If the test fails, do not reload and
   do not delete the firewall table.
4. After that reload has removed the site, delete only this table:

```sh
nft delete table inet lewo_isolated_test
```

Leave every other server block and every other firewall table as they were.
Do not restart unrelated services.
