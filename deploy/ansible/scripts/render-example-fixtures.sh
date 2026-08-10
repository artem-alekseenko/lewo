#!/usr/bin/env bash
# Refresh checked-in production fixtures from the authoritative Ansible render.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="${LEWO_RENDER_OUTPUT:-$(mktemp -d /tmp/lewo-render.XXXXXX)}"
export LEWO_RENDER_OUTPUT="$OUT"
export ANSIBLE_CONFIG="${ROOT}/deploy/ansible/ansible.cfg"

ansible-playbook \
  -i localhost, \
  -c local \
  "${ROOT}/deploy/ansible/playbooks/render-production.yml"

FIXTURES="${ROOT}/agent-orchestration/deploy/production"
mkdir -p "${FIXTURES}/systemd" "${FIXTURES}/env" "${FIXTURES}/network" "${FIXTURES}/compose"

cp -a "${OUT}/systemd/." "${FIXTURES}/systemd/"
cp -a "${OUT}/env/." "${FIXTURES}/env/"
cp -a "${OUT}/network/." "${FIXTURES}/network/"
cp -a "${OUT}/temporal/docker-compose.yml" "${FIXTURES}/compose/docker-compose.production.yml"
cp -a "${OUT}/temporal/server-config.yaml" "${FIXTURES}/compose/server-config.yaml"
cp -a "${OUT}/temporal/dynamic-config.yaml" "${FIXTURES}/compose/dynamic-config.yaml"
cp -a "${OUT}/temporal/runtime-images.env" "${FIXTURES}/compose/runtime-images.env"
mkdir -p "${FIXTURES}/lifecycle"
cp -a "${OUT}/lifecycle/." "${FIXTURES}/lifecycle/"

python3 <<PY
import json, pathlib, yaml
root = pathlib.Path("${ROOT}")
role = root / "deploy/ansible/roles/lewo_agent_orchestration"
pins = yaml.safe_load((role / "vars/pins.yml").read_text())
caps = yaml.safe_load((role / "vars/capability_matrix.yml").read_text())
fixtures = root / "agent-orchestration/deploy/production"
(fixtures / "pins.json").write_text(json.dumps(pins, indent=2, sort_keys=True) + "\n")
(fixtures / "capability-matrix.json").write_text(
    json.dumps(caps["lewo_capability_roots"], indent=2, sort_keys=True) + "\n"
)
(fixtures / "role-fs-matrix.json").write_text(
    json.dumps(caps["lewo_role_filesystem_matrix"], indent=2, sort_keys=True) + "\n"
)
print(f"synced fixtures from ansible render at {root}")
PY

echo "Rendered fixtures under ${FIXTURES} from ${OUT}"
