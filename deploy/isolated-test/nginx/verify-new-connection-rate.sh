#!/bin/sh
# Static check for the isolated test.lewo.app nginx template.
# Confirms the shared IPv4/IPv6 TCP and QUIC listeners, the test
# certificate, and the isolated upstream. Does not load a firewall table
# and does not reload nginx.
#
# The shared TCP new-connection rate and the extended publication checks
# are deferred. Arguments such as --ready-to-publish and --loaded are
# refused so they cannot report a firewall rate that this release does
# not install.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
conf="$root/test.lewo.app.conf"
readme="$root/README.md"
nft_file="$root/test.lewo.app.nft"

if [ "$#" -ne 0 ]; then
    echo "extended checks are deferred; no firewall or publication argument is accepted" >&2
    exit 1
fi

code=$(grep -v '^[[:space:]]*#' "$conf" || true)

listens=$(printf '%s\n' "$code" | sed -n 's/^[[:space:]]*\(listen .*\)/\1/p')
expected=$(printf '%s\n' \
    'listen 443 ssl;' \
    'listen [::]:443 ssl;' \
    'listen 443 quic;' \
    'listen [::]:443 quic;')
if [ "$listens" != "$expected" ]; then
    echo "listen directives must be the shared IPv4/IPv6 TCP and QUIC listeners, without reuseport" >&2
    exit 1
fi

if printf '%s\n' "$code" | grep -q 'reuseport'; then
    echo "reuseport would duplicate the existing shared listeners" >&2
    exit 1
fi

if printf '%s\n' "$code" | grep -q 'default_server'; then
    echo "default_server is not allowed on the shared listeners" >&2
    exit 1
fi

if printf '%s\n' "$code" | grep -Eq '192\.0\.2\.1|88\.216\.211\.2'; then
    echo "the template must not bind a dedicated or production address" >&2
    exit 1
fi

if printf '%s\n' "$code" | grep -q 'limit_req'; then
    echo "HTTP limit_req is not a shared TCP limit, and that limit is deferred" >&2
    exit 1
fi

names=$(printf '%s\n' "$code" | sed -n 's/^[[:space:]]*server_name //p')
if [ "$names" != 'test.lewo.app;' ]; then
    echo "the only server_name is test.lewo.app" >&2
    exit 1
fi

for needle in \
    'ssl_certificate /etc/letsencrypt/live/test.lewo.app/fullchain.pem;' \
    'ssl_certificate_key /etc/letsencrypt/live/test.lewo.app/privkey.pem;' \
    'server 127.0.0.1:18080 max_conns=64;'
do
    if ! printf '%s\n' "$code" | grep -F -q "$needle"; then
        echo "template is missing: $needle" >&2
        exit 1
    fi
done

if printf '%s\n' "$code" | grep -Eq '127\.0\.0\.1:(8080|4000)'; then
    echo "the only upstream is 127.0.0.1:18080" >&2
    exit 1
fi

if grep -q 'remains under the 256' "$readme"; then
    echo "README still claims a headerless connection is inside the HTTP cap" >&2
    exit 1
fi

for needle in \
    'Do not add' \
    'reuseport' \
    'The shared TCP limit is deferred.' \
    'Extended checks are deferred.' \
    'No new firewall rule is required for this staging release.' \
    'nginx -t' \
    'do not reload' \
    'not counted by'
do
    if ! grep -F -q "$needle" "$readme"; then
        echo "README is missing: $needle" >&2
        exit 1
    fi
done

if grep -E -q 'nft -f|nft delete' "$readme"; then
    echo "README must not load or delete a firewall table" >&2
    exit 1
fi

nft_code=$(grep -v '^[[:space:]]*#' "$nft_file" || true)
if printf '%s\n' "$nft_code" | grep -q '[^[:space:]]'; then
    echo "no new firewall rule is required; the nft file must not install a table" >&2
    exit 1
fi

echo "shared listeners: tcp/443 and quic/443 on ipv4 and ipv6; no new firewall rule"
