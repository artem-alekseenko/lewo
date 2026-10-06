#!/usr/bin/env bash
# Trusted non-production adapter between the Node Firebase fixture and the feature-gated
# Rust Policy Principal Provisioning Boundary. It never reads bearer tokens.

set -euo pipefail

usage() {
  printf 'usage: %s <provision|cleanup> --input ABSOLUTE_MANIFEST_PATH\n' "$0" >&2
  exit 2
}

[[ $# -eq 3 ]] || usage
action="$1"
[[ "${action}" == "provision" || "${action}" == "cleanup" ]] || usage
[[ "$2" == "--input" ]] || usage
manifest="$3"
[[ "${manifest}" = /* && -f "${manifest}" ]] || usage

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/../.." && pwd)"
compose_file="${repo_root}/deploy/compose.yaml"

export LEWO_K6_POLICY_MANIFEST_FILE="${manifest}"
docker compose -f "${compose_file}" --profile load run --build --rm -T \
  policy-fixture "${action}" --input /run/lewo/k6/identities.json
