#!/usr/bin/env bash
# Operator entry point from a checkout of this repository.
# The isolated Ansible role runs the same script directly on the stand
# host and does not need this checkout.
set -euo pipefail
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
target=$here/ansible/roles/lewo_isolated_test/files/provision-secrets.sh
if [[ ! -f "$target" ]]; then
  echo "secret provisioning failed: provisioning script is missing" >&2
  exit 1
fi
exec "$target" "$@"
