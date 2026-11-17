#!/bin/sh
# Confirm the isolated test.lewo.app new-connection rate is a firewall
# limit on new TCP handshakes to the dedicated listener address.
# File checks do not load the table and do not reload nginx.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
conf="$root/test.lewo.app.conf"
nft_file="$root/test.lewo.app.nft"
readme="$root/README.md"
ready=0
loaded=0

for arg in "$@"; do
    case "$arg" in
        --ready-to-publish) ready=1 ;;
        --loaded) loaded=1 ;;
        *)
            echo "usage: verify-new-connection-rate.sh [--ready-to-publish] [--loaded]" >&2
            exit 2
            ;;
    esac
done

listen_addr=$(sed -n 's/^[[:space:]]*listen \([0-9][0-9.]*\):443 ssl;$/\1/p' "$conf")
nft_addr=$(sed -n 's/^[[:space:]]*ip daddr \([0-9][0-9.]*\) tcp dport 443 ct state new limit rate over 2\/second burst 256 packets drop$/\1/p' "$nft_file")

if [ -z "$listen_addr" ] || [ -z "$nft_addr" ] || [ "$listen_addr" != "$nft_addr" ]; then
    echo "listen address and firewall address must be the same dedicated IPv4 address" >&2
    exit 1
fi

case "$listen_addr" in
    0.0.0.0|88.216.211.2)
        echo "refusing wildcard or production listener address $listen_addr" >&2
        exit 1
        ;;
esac

if [ "$(grep -c '^[[:space:]]*listen ' "$conf")" -ne 1 ]; then
    echo "the http site must have exactly one listen directive" >&2
    exit 1
fi

if grep -v '^[[:space:]]*#' "$conf" | grep -q 'limit_req'; then
    echo "HTTP limit_req is not the new-connection rate" >&2
    exit 1
fi

if grep -q 'remains under the 256' "$readme"; then
    echo "README still claims a headerless connection is inside the HTTP cap" >&2
    exit 1
fi

for needle in \
    'ct state new' \
    'nginx -t' \
    'do not reload' \
    'not counted by'
do
    if ! grep -q "$needle" "$readme"; then
        echo "README is missing: $needle" >&2
        exit 1
    fi
done

if [ "$ready" -eq 1 ]; then
    case "$listen_addr" in
        192.0.2.*|198.51.100.*|203.0.113.*)
            echo "refusing documentation address $listen_addr before publication" >&2
            exit 1
            ;;
    esac
fi

if [ "$loaded" -eq 1 ]; then
    live=$(nft list table inet lewo_isolated_test)
    for needle in \
        "ip daddr $listen_addr tcp dport 443 ct state new limit rate over 2/second burst 256 packets drop"
    do
        if ! printf '%s\n' "$live" | grep -q "$needle"; then
            echo "loaded firewall table does not enforce the new-connection rate" >&2
            exit 1
        fi
    done
fi

echo "new-connection rate: $listen_addr tcp/443 ct state new 2/second burst 256"
