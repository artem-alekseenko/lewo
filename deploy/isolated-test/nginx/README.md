# Isolated test stand nginx site

Standalone site template: `test.lewo.app.conf`.

This file is preparation for a later operator install. It does not install
the site, load a firewall table, reload nginx, issue a certificate, or
change any other server. The production TLS product remains unselected.

## Include

Include `test.lewo.app.conf` once from the nginx `http` context, for example
from `sites-enabled`. Do not include it inside a `server` block. Do not add
`default_server`. Do not edit any other server block. The only `server_name`
in the template is `test.lewo.app`.

## Listeners

The site joins the existing shared TCP and QUIC listeners on IPv4 and IPv6.
It does not open a dedicated address.

- IPv4 TCP: `listen 443 ssl;`
- IPv6 TCP: `listen [::]:443 ssl;`
- IPv4 QUIC: `listen 443 quic;`
- IPv6 QUIC: `listen [::]:443 quic;`

Those sockets already exist and already use `reuseport`. Do not add
`reuseport` on any listen line in this file. A second `reuseport` on the
same address and port is a duplicate listen option, and `nginx -t` fails.

Do not bind `192.0.2.1`. Do not bind `88.216.211.2` as its own listener.
Do not add `default_server`. The earlier dedicated-address listener is not
used for this staging release.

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
That cap is not the shared TCP new-connection rate.

## Deferred for this staging release

The shared TCP limit is deferred. A handshake limit on the shared sockets
would count every name on those sockets, so this release does not add one.
Extended checks are deferred. That includes a loaded-firewall proof and a
dedicated-address publication check.

No new firewall rule is required for this staging release. Do not load
`test.lewo.app.nft`. Do not create a firewall table for this site, and do
not delete one in order to publish it.

## Test, then reload

Do this before every reload, including the reload that publishes this site
and the reload that removes it. Stop when the test fails. Do not reload
when the test fails.

1. Test the nginx configuration:

```sh
nginx -t
```

2. Reload only when that command exited 0:

```sh
nginx -s reload
```

If `nginx -t` fails, do not reload. One reload switches this site and leaves
the previously loaded configuration in place when the test fails.

## Remove this site

1. Disable only `test.lewo.app.conf`.
2. Run `nginx -t`.
3. Reload only when the test exits 0. If the test fails, do not reload.
4. Leave every firewall table as it was. This release did not add one.

Leave every other server block as it was. Do not restart unrelated services.
