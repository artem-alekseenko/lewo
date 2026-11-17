#!/usr/bin/env bash
# Test nginx, then reload. A failed test must not reload.
set -euo pipefail

if ! nginx -t; then
  echo "nginx -t failed; not reloading" >&2
  exit 1
fi
nginx -s reload
echo "nginx reloaded"
