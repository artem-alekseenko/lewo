#!/usr/bin/env bash
# Disposable Temporal mTLS infrastructure smoke (TA013.2 §S).
# Consumes the real Ansible/Jinja production Compose render (+ minimal smoke overrides).
# Exit 77 = UNEXECUTED (Docker unavailable). Exit 0 = PASS.
set -euo pipefail

if ! command -v docker >/dev/null; then
  echo "TA013.2 Docker smoke UNEXECUTED: docker unavailable"
  exit 77
fi
if ! docker info >/dev/null 2>&1; then
  echo "TA013.2 Docker smoke UNEXECUTED: docker daemon unavailable"
  exit 77
fi
if ! command -v ansible-playbook >/dev/null; then
  echo "TA013.2 Docker smoke UNEXECUTED: ansible-playbook unavailable"
  exit 77
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$ROOT/.." && pwd)"
WORKDIR="$(mktemp -d /tmp/lewo-smoke.XXXXXX)"
PROJECT="lewo-ta0132-smoke-$$"
HOST_PORT=17233
PROBE_BIN="$WORKDIR/lewo-temporal-probe"
IMAGE_TAG="lewo-temporal-server:1.31.2-smoke"

cleanup() {
  docker compose -p "$PROJECT" -f "$WORKDIR/temporal/docker-compose.yml" down -v --remove-orphans >/dev/null 2>&1 || true
  rm -rf "$WORKDIR"
}
trap cleanup EXIT

mkdir -p "$WORKDIR/tls/server" \
  "$WORKDIR/tls/clients/admin" \
  "$WORKDIR/tls/clients/executor" \
  "$WORKDIR/tls/clients/operator" \
  "$WORKDIR/tls/clients/unknown" \
  "$WORKDIR/temporal/secrets"

# Synthetic CA + identities (openssl). CN must match ClaimMapper expectations.
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$WORKDIR/tls/ca.key" -out "$WORKDIR/tls/ca.pem" \
  -days 1 -subj "/CN=lewo-smoke-ca" >/dev/null 2>&1

make_cert() {
  local cn="$1" outdir="$2"
  openssl req -newkey rsa:2048 -nodes -keyout "$outdir/key.pem" -out "$outdir/csr.pem" \
    -subj "/CN=$cn" >/dev/null 2>&1
  openssl x509 -req -in "$outdir/csr.pem" -CA "$WORKDIR/tls/ca.pem" -CAkey "$WORKDIR/tls/ca.key" \
    -CAcreateserial -out "$outdir/cert.pem" -days 1 >/dev/null 2>&1
  rm -f "$outdir/csr.pem"
  chmod 0400 "$outdir/key.pem"
}

make_cert lewo-temporal-admin "$WORKDIR/tls/clients/admin"
make_cert lewo-executor "$WORKDIR/tls/clients/executor"
make_cert lewo-operator "$WORKDIR/tls/clients/operator"
make_cert unknown-client "$WORKDIR/tls/clients/unknown"

for name in frontend internode; do
  openssl req -newkey rsa:2048 -nodes -keyout "$WORKDIR/tls/server/${name}.key" \
    -out "$WORKDIR/tls/server/${name}.csr" -subj "/CN=temporal-${name}" >/dev/null 2>&1
  openssl x509 -req -in "$WORKDIR/tls/server/${name}.csr" -CA "$WORKDIR/tls/ca.pem" \
    -CAkey "$WORKDIR/tls/ca.key" -CAcreateserial -out "$WORKDIR/tls/server/${name}.crt" -days 1 \
    -extfile <(printf "subjectAltName=DNS:temporal-%s,DNS:localhost,IP:127.0.0.1" "$name") >/dev/null 2>&1
  rm -f "$WORKDIR/tls/server/${name}.csr"
  if chown 65532:65532 "$WORKDIR/tls/server/${name}.key" 2>/dev/null; then
    chmod 0400 "$WORKDIR/tls/server/${name}.key"
  else
    chmod 0444 "$WORKDIR/tls/server/${name}.key"
  fi
  chmod 0444 "$WORKDIR/tls/server/${name}.crt"
done
rm -f "$WORKDIR/tls/ca.key"

printf 'smoke-temporal-db-password\n' > "$WORKDIR/temporal/secrets/postgres_password"
if chown 65532:65532 "$WORKDIR/temporal/secrets/postgres_password" 2>/dev/null; then
  chmod 0400 "$WORKDIR/temporal/secrets/postgres_password"
else
  chmod 0444 "$WORKDIR/temporal/secrets/postgres_password"
fi

echo "==> build custom Temporal image + Go probe"
docker build -t "$IMAGE_TAG" \
  --build-arg GOLANG_IMAGE=golang:1.26.4@sha256:f96cc555eb8db430159a3aa6797cd5bae561945b7b0fe7d0e284c63a3b291609 \
  --build-arg RUNTIME_IMAGE=gcr.io/distroless/static-debian12:nonroot@sha256:f5b485ea962d9bd1186b2f6b3a061191539b905b82ec395de78cbfae51f20e35 \
  "$ROOT/temporal-server"
IMAGE_ID="$(docker image inspect --format '{{.Id}}' "$IMAGE_TAG")"
case "$IMAGE_ID" in
  sha256:*) ;;
  *)
    echo "FAIL: docker did not return an image Id for $IMAGE_TAG (got $IMAGE_ID)"
    exit 1
    ;;
esac
echo "immutable image identity: $IMAGE_ID"

(
  cd "$ROOT/temporal-server"
  GOTOOLCHAIN=go1.26.4 go build -o "$PROBE_BIN" ./cmd/lewo-temporal-probe
)

echo "==> authoritative Ansible render (production templates)"
RENDER_OUT="$WORKDIR/render"
mkdir -p "$RENDER_OUT"
ANSIBLE_CONFIG="$REPO/deploy/ansible/ansible.cfg" \
LEWO_RENDER_OUTPUT="$RENDER_OUT" \
LEWO_TEMPORAL_IMAGE_REF="$IMAGE_ID" \
ansible-playbook -i localhost, -c local \
  -e "lewo_base=$WORKDIR" \
  -e "lewo_temporal_host_port=$HOST_PORT" \
  -e "temporal_server_image_ref=$IMAGE_ID" \
  -e "lewo_temporal_volume_name=${PROJECT}_temporal-postgres" \
  -e "lewo_temporal_namespace=lewo-agent-production" \
  "$REPO/deploy/ansible/playbooks/render-production.yml"

# Use the rendered temporal stack in-place under WORKDIR (lewo_base=$WORKDIR).
cp -a "$RENDER_OUT/temporal/." "$WORKDIR/temporal/"
# Compose project name override for isolation (allowed smoke substitution).
# Structural topology / security fields come from production templates.
if grep -q '^name:' "$WORKDIR/temporal/docker-compose.yml"; then
  sed -i "1s/^name:.*/name: $PROJECT/" "$WORKDIR/temporal/docker-compose.yml"
fi

COMPOSE=(docker compose -p "$PROJECT" -f "$WORKDIR/temporal/docker-compose.yml")
cd "$WORKDIR/temporal"

# Prove rendered Compose uses immutable Id and not stock server / hardcoded 999:999
grep -q "$IMAGE_ID" docker-compose.yml || { echo "FAIL: rendered compose missing image Id"; exit 1; }
if grep -Eq '^\s*image:\s*temporalio/server\b' docker-compose.yml; then
  echo "FAIL: stock temporalio/server present"
  exit 1
fi
if grep -Eq 'user:\s*"?999:999"?' docker-compose.yml; then
  echo "FAIL: hardcoded postgres user 999:999 in rendered compose"
  exit 1
fi
# Prove rendered reference starts the exact built image
RESOLVED="$("${COMPOSE[@]}" config --images | grep -F "$IMAGE_ID" || true)"
[[ -n "$RESOLVED" ]] || {
  # compose config --images may print the sha256 Id directly
  "${COMPOSE[@]}" config | grep -q "$IMAGE_ID" || {
    echo "FAIL: compose config does not reference built image Id"
    exit 1
  }
}

echo "==> empty volume postgres bootstrap"
"${COMPOSE[@]}" up -d postgres
for i in $(seq 1 60); do
  "${COMPOSE[@]}" exec -T postgres pg_isready -U temporal -d temporal && break
  sleep 2
done

echo "==> schema gate (first run)"
if ! "${COMPOSE[@]}" up --abort-on-container-exit --exit-code-from schema schema; then
  echo "TA013.2 Docker smoke FAIL: schema setup (first run)"
  "${COMPOSE[@]}" logs schema >&2 || true
  exit 1
fi

echo "==> schema gate (second run — must succeed without hiding errors)"
if ! "${COMPOSE[@]}" up --abort-on-container-exit --exit-code-from schema schema; then
  echo "TA013.2 Docker smoke FAIL: schema setup (second/idempotent run)"
  "${COMPOSE[@]}" logs schema >&2 || true
  exit 1
fi

echo "==> start temporal + mTLS/gRPC readiness"
"${COMPOSE[@]}" up -d temporal
ready=0
for i in $(seq 1 90); do
  if "$PROBE_BIN" -address "127.0.0.1:$HOST_PORT" \
    -ca "$WORKDIR/tls/ca.pem" \
    -cert "$WORKDIR/tls/clients/admin/cert.pem" \
    -key "$WORKDIR/tls/clients/admin/key.pem" \
    -server-name temporal-frontend \
    -op get-system-info \
    -expect allow >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 2
done
if [[ "$ready" -ne 1 ]]; then
  echo "FAIL: temporal mTLS/gRPC readiness probe"
  "${COMPOSE[@]}" logs temporal >&2 || true
  exit 1
fi
echo "temporal frontend mTLS/gRPC ready"

run_probe() {
  local identity="$1" expect="$2" op="$3" ns="${4:-}"
  local cert="$WORKDIR/tls/clients/$identity/cert.pem"
  local key="$WORKDIR/tls/clients/$identity/key.pem"
  local args=(
    -address "127.0.0.1:$HOST_PORT"
    -ca "$WORKDIR/tls/ca.pem"
    -server-name temporal-frontend
    -op "$op"
    -expect "$expect"
    -timeout 6s
  )
  if [[ -n "$ns" ]]; then
    args+=(-namespace "$ns")
  fi
  if [[ "$identity" != "none" ]]; then
    args+=(-cert "$cert" -key "$key")
  fi
  "$PROBE_BIN" "${args[@]}"
}

echo "==> namespace bootstrap (admin)"
set +e
desc_out="$("${COMPOSE[@]}" --profile admin run --rm --entrypoint temporal \
  -v "$WORKDIR/tls:/run/lewo-tls:ro" admin-tools \
  operator namespace describe --namespace lewo-agent-production \
  --address temporal:7233 \
  --tls-ca-path /run/lewo-tls/ca.pem \
  --tls-cert-path /run/lewo-tls/clients/admin/cert.pem \
  --tls-key-path /run/lewo-tls/clients/admin/key.pem \
  --tls-server-name temporal-frontend 2>&1)"
desc_rc=$?
set -e
if [[ "$desc_rc" -ne 0 ]]; then
  if echo "$desc_out" | grep -Eiq 'NamespaceNotFound|not found'; then
    "${COMPOSE[@]}" --profile admin run --rm --entrypoint temporal \
      -v "$WORKDIR/tls:/run/lewo-tls:ro" admin-tools \
      operator namespace create --namespace lewo-agent-production \
      --address temporal:7233 \
      --tls-ca-path /run/lewo-tls/ca.pem \
      --tls-cert-path /run/lewo-tls/clients/admin/cert.pem \
      --tls-key-path /run/lewo-tls/clients/admin/key.pem \
      --tls-server-name temporal-frontend
  else
    echo "$desc_out" >&2
    echo "FAIL: namespace describe unexpected error"
    exit 1
  fi
fi
run_probe admin allow describe-namespace lewo-agent-production

echo "==> authorization matrix"
# TLS: no client certificate
run_probe none tls-deny get-system-info
# TLS/authz: unknown DN
run_probe unknown deny get-system-info
# Worker GetSystemInfo (namespace="")
run_probe executor allow get-system-info
# Worker poll (deadline after auth is allow)
run_probe executor allow poll-workflow-task-queue lewo-agent-production
# Worker StartWorkflow + RegisterNamespace denied
run_probe executor deny start-workflow lewo-agent-production
run_probe executor deny register-namespace evil-ns
# Worker wrong namespace
run_probe executor deny poll-workflow-task-queue wrong-namespace
# Operator StartWorkflow allowed (no Worker required)
run_probe operator allow start-workflow lewo-agent-production
# Operator admin APIs denied
run_probe operator deny register-namespace evil-ns-op
# Operator wrong namespace
run_probe operator deny start-workflow wrong-namespace
# Admin namespace describe already proven above

echo "==> no host-public postgres; temporal on localhost mapping"
pg_json="$("${COMPOSE[@]}" ps postgres --format json 2>/dev/null || true)"
if echo "$pg_json" | grep -Eq '"PublishedPort":\s*[1-9]'; then
  echo "FAIL: postgres published on host"
  exit 1
fi
temporal_bind="$("${COMPOSE[@]}" port temporal 7233)"
echo "$temporal_bind" | grep -q '127.0.0.1' || {
  echo "FAIL: temporal not bound to localhost ($temporal_bind)"
  exit 1
}

echo "==> restart temporal retains postgres state (persistence)"
"${COMPOSE[@]}" restart temporal
ready=0
for i in $(seq 1 90); do
  if "$PROBE_BIN" -address "127.0.0.1:$HOST_PORT" \
    -ca "$WORKDIR/tls/ca.pem" \
    -cert "$WORKDIR/tls/clients/admin/cert.pem" \
    -key "$WORKDIR/tls/clients/admin/key.pem" \
    -server-name temporal-frontend \
    -op describe-namespace \
    -namespace lewo-agent-production \
    -expect allow >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 2
done
[[ "$ready" -eq 1 ]] || { echo "FAIL: persistence-after-restart"; exit 1; }

echo "==> existing volume reuse (postgres restart)"
"${COMPOSE[@]}" restart postgres
for i in $(seq 1 60); do
  "${COMPOSE[@]}" exec -T postgres pg_isready -U temporal -d temporal && break
  sleep 2
done
# Temporal may briefly lose DB connectivity across postgres restart; wait for mTLS/gRPC again.
ready=0
for i in $(seq 1 90); do
  if "$PROBE_BIN" -address "127.0.0.1:$HOST_PORT" \
    -ca "$WORKDIR/tls/ca.pem" \
    -cert "$WORKDIR/tls/clients/admin/cert.pem" \
    -key "$WORKDIR/tls/clients/admin/key.pem" \
    -server-name temporal-frontend \
    -op describe-namespace \
    -namespace lewo-agent-production \
    -expect allow >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 2
done
[[ "$ready" -eq 1 ]] || { echo "FAIL: existing volume reuse / temporal recovery"; exit 1; }
run_probe admin allow describe-namespace lewo-agent-production

echo "TA013.2 Docker smoke PASS (full §S authorization matrix)"
