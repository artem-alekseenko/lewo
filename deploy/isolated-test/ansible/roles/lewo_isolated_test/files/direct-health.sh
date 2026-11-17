#!/usr/bin/env bash
# Direct loopback health. Redirects are not followed.
set -euo pipefail

check() {
  local code
  code=$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' --max-redirs 0 \
    "http://127.0.0.1:18080$1") || {
    echo "direct health" >&2
    exit 1
  }
  [[ "$code" == "200" ]] || {
    echo "direct health" >&2
    exit 1
  }
}

check /live
check /ready
echo "direct health ok"
