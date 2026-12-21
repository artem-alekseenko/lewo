#!/bin/sh
# Bounded readiness gate for the Compose load-profile k6 one-shot (T292).
# Waits until each direct /live and /ready response is exactly HTTP 200
# (redirects rejected), then runs the pinned scenario.
# Extra arguments are ignored so k6 always runs the scenario argv below.
# Tokens and probe bodies are never printed.

set -eu

base="${LEWO_K6_BASE_URL:-http://app:8080}"
timeout="${LEWO_K6_READY_TIMEOUT_SEC:-90}"

case "${timeout}" in
  ''|*[!0-9]*)
    printf 'k6 FAIL: LEWO_K6_READY_TIMEOUT_SEC must be a non-negative integer\n' >&2
    exit 1
    ;;
esac

# BusyBox wget treats 2xx (including 201/204) and followed redirects as
# success, so wget exit status is not readiness. Parse -S headers: the
# direct response must be the only HTTP status line and it must be 200.
probe_direct_http_200() {
  url="$1"
  headers="$(wget -q -S -O /dev/null -T 5 "${url}" 2>&1)" || true
  codes="$(printf '%s\n' "${headers}" | awk '$1 ~ /^HTTP\// { print $2 }')"
  n="$(printf '%s\n' "${codes}" | awk 'NF { c++ } END { print c+0 }')"
  first="$(printf '%s\n' "${codes}" | awk 'NF { print; exit }')"
  [ "${n}" = "1" ] && [ "${first}" = "200" ]
}

# The scenario is chosen from a fixed list, never from a free path.
case "${LEWO_K6_SCENARIO:-onboarding}" in
  onboarding) scenario=/scripts/onboarding_capacity.js ;;
  vocabulary) scenario=/scripts/vocabulary_capacity.js ;;
  *)
    printf 'k6 FAIL: LEWO_K6_SCENARIO must be onboarding or vocabulary\n' >&2
    exit 1
    ;;
esac

i=0
while [ "${i}" -lt "${timeout}" ]; do
  if probe_direct_http_200 "${base}/live" && probe_direct_http_200 "${base}/ready"; then
    exec k6 run "${scenario}"
  fi
  i=$((i + 1))
  sleep 1
done

printf 'k6 FAIL: application /live and /ready did not return HTTP 200 within %ss\n' "${timeout}" >&2
exit 1
