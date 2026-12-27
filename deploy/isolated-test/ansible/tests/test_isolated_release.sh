#!/usr/bin/env bash
# Acceptance checks for the isolated release role.
# No registry, Docker daemon, or nginx master is contacted.
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")/../../../.." && pwd)
role=$root/deploy/isolated-test/ansible/roles/lewo_isolated_test
release=$role/tasks/release.yml
playbook=$root/deploy/isolated-test/ansible/playbooks/isolated-release.yml
directories=$root/deploy/isolated-test/ansible/playbooks/isolated-directories.yml
site=$role/files/test.lewo.app.conf
tls=$root/deploy/isolated-test/nginx/test.lewo.app.conf
skip=$root/deploy/isolated-test/ansible/integration/certbot-standalone-skip.yml
group_vars=$root/deploy/isolated-test/ansible/integration/group_vars.yml
readme=$root/deploy/isolated-test/ansible/README.md
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "isolated release test failed: $1" >&2
  exit 1
}

grep -q 'hosts: web' "$playbook" || fail "playbook host"
grep -q 'connection: ssh' "$playbook" || fail "playbook connection"
if grep -q 'hosts: localhost' "$playbook" || grep -q 'connection: local' "$playbook"; then
  fail "playbook host"
fi
grep -q 'lewo_isolated_release_enabled: true' "$playbook" || fail "release flag"
if grep -q 'lewo_isolated_release_enabled: true' "$directories"; then
  fail "directories playbook publishes the release"
fi
if grep -n -E 'delegate_to:|ansible\.builtin\.(get_url|uri|git):|setfacl|compose[[:space:]]+down' \
  "$playbook" "$release"; then
  fail "remote fetch or volume deletion"
fi
if grep -q 'nft' "$site"; then
  fail "firewall load"
fi

python3 - "$release" <<'PY' || fail "task order"
import sys
path = sys.argv[1]
names = []
for line in open(path, encoding="utf-8"):
    if line.startswith("- name: "):
        names.append(line[len("- name: "):].rstrip("\n"))
required = [
    "Read the isolated image digest",
    "Refuse a digest, image name, or site that cannot be published",
    "Record the private image reference",
    "Log in to GHCR without writing the credential into the stand",
    "Pull the private GHCR digest",
    "Require the pulled digest and the unprivileged image user",
    "Start postgres and wait until it is healthy",
    "Run migrate",
    "Require migrate ok",
    "Run login-roles",
    "Run catalogue-import",
    "Start the collector",
    "Check the host before starting the app",
    "Refuse to start the app when the pre-app check fails",
    "Start the app",
    "Read isolated liveness and readiness directly",
    "Refuse nginx when direct health is not HTTP 200",
    "Refuse TLS publication when the test certificate is absent",
    "Install the test site on the shared listeners",
    "Validate nginx and reload only when the test passes",
    "Restore the previous test site when nginx was not reloaded",
    "Stop when nginx was not reloaded",
]
cursor = 0
for name in required:
    while cursor < len(names) and names[cursor] != name:
        cursor += 1
    if cursor == len(names):
        raise SystemExit(name)
    cursor += 1
text = open(path, encoding="utf-8").read()
reload_at = text.index("Validate nginx and reload only when the test passes")
tail = text[reload_at:]
if "failed_when: false" not in tail.split("- name: ", 1)[0] and "failed_when: false" not in text[reload_at:text.index("Restore the previous test site")]:
    raise SystemExit("reload task must record a failed test")
if "nginx -s reload" in text or "state: reloaded" in text:
    raise SystemExit("reload is not behind the configuration test")
PY

python3 - "$release" <<'PY' || fail "one-shot stops running dependencies"
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
if re.search(r"abort-on-container-exit|exit-code-from", text):
    raise SystemExit("abort stops running dependencies")

def command_argv(task_name):
    at = text.index(f"- name: {task_name}\n")
    nxt = text.find("\n- name: ", at + 1)
    block = text[at:] if nxt < 0 else text[at:nxt]
    if "argv:" not in block:
        raise SystemExit(f"missing argv for {task_name}")
    argv = []
    seen = False
    for line in block.splitlines():
        if line.strip() == "argv:":
            seen = True
            continue
        if not seen:
            continue
        match = re.match(r"^\s+- (.+)$", line)
        if not match:
            break
        argv.append(match.group(1).strip().strip("'\""))
    return argv

def tail(task_name, count):
    argv = command_argv(task_name)
    if len(argv) < count:
        raise SystemExit(task_name)
    return argv[-count:]

expected = {
    "Start postgres and wait until it is healthy": ["up", "-d", "--wait", "postgres"],
    "Run migrate": ["oneshot", "migrate"],
    "Run login-roles": ["oneshot", "login-roles"],
    "Run catalogue-import": ["oneshot", "catalogue-import"],
    "Start the collector": ["up", "-d", "otel-collector"],
    "Start the app": ["up", "-d", "app"],
}
for task_name, want in expected.items():
    got = tail(task_name, len(want))
    if got != want:
        raise SystemExit(f"{task_name}: {got}")
PY

python3 - "$site" "$tls" <<'PY' || fail "shared listener template drifted"
import pathlib, sys
site = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
tls = pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")
if not site.endswith(tls):
    raise SystemExit("drift")
PY
listen=$(grep -E '^[[:space:]]*listen ' "$site")
expected=$(cat <<'EOF'
    listen 80;
    listen [::]:80;
    listen 443 ssl;
    listen [::]:443 ssl;
    listen 443 quic;
    listen [::]:443 quic;
EOF
)
[[ "$listen" == "$expected" ]] || {
  printf '%s\n' "$listen" >&2
  fail "listen lines"
}
grep -q 'location ^~ /.well-known/acme-challenge/' "$site" || fail "acme path"
grep -q 'root /var/www/certbot;' "$site" || fail "acme root"
if grep -q 'return 503' "$site"; then
  fail "placeholder status"
fi
grep -q 'server 127.0.0.1:18080' "$site" || fail "upstream"
if grep -E '^[[:space:]]*listen .*reuseport' "$site"; then
  fail "duplicate reuseport"
fi

python3 - "$site" "$tls" <<'PY' || fail "http3 advertisement"
import pathlib, re, sys
site = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
tls = pathlib.Path(sys.argv[2]).read_text(encoding="utf-8")
alt_svc = re.compile(
    r"""(?m)^[ \t]*add_header Alt-Svc 'h3=":443"; ma=86400';$"""
)
http2 = re.compile(r"(?m)^[ \t]*http2 on;$")
quic = re.compile(r"(?m)^[ \t]*listen (?:\[::\]:)?443 quic;$")

def problems(text):
    found = []
    if not http2.search(text):
        found.append("http2")
    if not alt_svc.search(text):
        found.append("alt-svc")
    if len(quic.findall(text)) < 1:
        found.append("quic")
    if re.search(r"(?m)^[ \t]*listen[^\n]*\bquic\b[^\n]*\bhttp2\b", text):
        found.append("http2-on-quic")
    if re.search(r"""h3=":(?!443")\d+""", text):
        found.append("alt-svc-port")
    return found

for label, text in (("site", site), ("template", tls)):
    found = problems(text)
    if found:
        raise SystemExit(f"{label}: {','.join(found)}")
if "test.lewo.app.nft" in site:
    raise SystemExit("firewall")

# Main failure path: a missing HTTP/2 flag or a different Alt-Svc port
# does not advertise this site's existing QUIC listener.
if problems(site.replace("http2 on;\n", "", 1)) != ["http2"]:
    raise SystemExit("missing http2 was accepted")
if "alt-svc-port" not in problems(site.replace('h3=":443"', 'h3=":8443"', 1)):
    raise SystemExit("foreign quic port was accepted")
PY

grep -q "cert_name == 'test.lewo.app'" "$skip" || fail "certbot skip"
grep -q 'lewo_isolated_release_enabled' "$skip" || fail "certbot flag"
if grep -q 'publish_standalone_tls: false' "$skip" "$group_vars"; then
  fail "clearing standalone publication also drops ACME bootstrap"
fi
grep -q 'lewo_isolated_release_enabled: true' "$group_vars" || fail "group vars"
grep -q 'nginx -t' "$readme" || fail "readme test before reload"
grep -q 'do not reload' "$readme" || fail "readme failed test"
grep -q 'acme-challenge' "$readme" || fail "readme acme"
grep -q 'down -v' "$readme" || fail "readme volume"
grep -q 'test.lewo.app.nft' "$readme" || fail "readme firewall"

helpers=(compose-step.sh check-before-app.sh direct-health.sh nginx-reload.sh)
for helper in "${helpers[@]}"; do
  grep -F -q -e "- ${helper}" "$release" || fail "helper copy ${helper}"
  grep -F -q "{{ lewo_isolated_deploy }}/${helper}" "$release" || fail "remote helper ${helper}"
  if grep -F -q "{{ role_path }}/files/${helper}" "$release"; then
    fail "helper still runs from the controller role path"
  fi
done
grep -F -q 'remote_src: false' "$release" || fail "helper source"
if grep -F -q 'LEWO_GHCR_TOKEN' "$release" "$readme"; then
  fail "registry token from the operator environment"
fi
if grep -F -q 'lewo_ghcr_token' "$release"; then
  fail "registry token fact"
fi
grep -F -q 'vault_lewo_test_registry_password is defined' "$release" || fail "missing registry password"
grep -F -q "(vault_lewo_test_registry_password | default('', true) | length) > 0" "$release" || fail "empty registry password"
grep -F -q 'stdin: "{{ vault_lewo_test_registry_password }}"' "$release" || fail "vault password stdin"
grep -F -q 'vault_lewo_test_registry_password' "$readme" || fail "readme vault variable"
grep -F -q 'Ansible Vault' "$readme" || fail "readme vault"
grep -F -q 'inventory' "$readme" || fail "readme inventory"
grep -F -q 'vault_lewo_test_registry_password' "$group_vars" || fail "inventory vault variable"
if grep -E '^[[:space:]]*vault_lewo_test_registry_password:' "$group_vars" "$release" "$readme" "$playbook"; then
  fail "plaintext registry password"
fi

python3 - "$release" <<'PY' || fail "remote helpers and registry password"
import sys
text = open(sys.argv[1], encoding="utf-8").read()
for line in text.splitlines():
    if "role_path" in line and "test.lewo.app.conf" not in line:
        raise SystemExit(line)
copy_at = text.index("- name: Copy release helper scripts onto the isolated host\n")
start_at = text.index("- name: Start postgres and wait until it is healthy\n")
if copy_at > start_at:
    raise SystemExit("helpers run before they are copied")
before = text[:copy_at]
for helper in ("compose-step.sh", "check-before-app.sh", "direct-health.sh", "nginx-reload.sh"):
    if f"/{helper}" in before:
        raise SystemExit(f"{helper} executed before copy")
login_at = text.index("- name: Log in to GHCR without writing the credential into the stand\n")
login_next = text.index("\n- name: ", login_at + 1)
login = text[login_at:login_next]
if "no_log: true" not in login:
    raise SystemExit("login task logs the password")
if "--password-stdin" not in login:
    raise SystemExit("password on the command line")
argv, stdin = login.split("stdin:", 1)
if "vault_lewo_test_registry_password" in argv:
    raise SystemExit("password in argv")
if "vault_lewo_test_registry_password" not in stdin:
    raise SystemExit("stdin is not the vault variable")
require_at = text.index("- name: Require a registry login without storing it in the stand\n")
require_next = text.index("\n- name: ", require_at + 1)
require = text[require_at:require_next]
if "vault_lewo_test_registry_password is defined" not in require:
    raise SystemExit("undefined password is not refused")
if "length) > 0" not in require:
    raise SystemExit("empty password is not refused")
if require_at > login_at:
    raise SystemExit("login runs before the password check")
PY

ansible-playbook --syntax-check "$playbook" >/dev/null
ansible-playbook --syntax-check "$directories" >/dev/null

expect_fail() {
  local needle=$1
  shift
  local err=$tmp/err status
  set +e
  "$@" >"$tmp/out" 2>"$err"
  status=$?
  set -e
  [[ "$status" -ne 0 ]] || fail "expected failure ($needle)"
  grep -q "$needle" "$err" || {
    cat "$err" >&2
    fail "missing failure text ($needle)"
  }
}

digest=$(printf 'a%.0s' {1..64})
expect_fail "image digest" bash -c '
  source "$1"
  LEWO_ISOLATED_IMAGE_DIGEST=latest
  refuse_digest
' bash "$role/files/compose-step.sh"
expect_fail "image digest" bash -c '
  source "$1"
  LEWO_ISOLATED_IMAGE_DIGEST=sha256:'"$digest"'
  refuse_digest
' bash "$role/files/compose-step.sh"
expect_fail "image digest" bash -c '
  source "$1"
  LEWO_ISOLATED_IMAGE_DIGEST='"${digest%a}"'
  refuse_digest
' bash "$role/files/compose-step.sh"
bash -c '
  source "$1"
  LEWO_ISOLATED_IMAGE_DIGEST='"$digest"'
  refuse_digest
  echo digest-ok
' bash "$role/files/compose-step.sh" | grep -q digest-ok || fail "lowercase digest"

step=$role/files/compose-step.sh
if grep -n -E 'abort-on-container-exit|exit-code-from' "$step"; then
  fail "one-shot abort stops running dependencies"
fi
grep -q -- '--no-deps' "$step" || fail "one-shot starts dependencies"
grep -q 'finish_oneshot "$code"' "$step" || fail "one-shot exit status was discarded"

expect_fail "one-shot exit" bash -c '
  source "$1"
  finish_oneshot "exited"
' bash "$step"
expect_fail "one-shot service" bash -c '
  source "$1"
  run_oneshot postgres
' bash "$step"
expect_fail "one-shot service" bash -c '
  source "$1"
  run_oneshot app
' bash "$step"
expect_fail "one-shot service" bash -c '
  source "$1"
  run_oneshot otel-collector
' bash "$step"
expect_fail "one-shot service" bash -c '
  source "$1"
  run_oneshot migrate extra
' bash "$step"

cat >"$tmp/docker" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "${LEWO_DOCKER_LOG:?}"
if [ "$1" = wait ]; then
  printf '%s\n' "${LEWO_ONESHOT_STATUS:?}"
  exit 0
fi
if [ "$1" = compose ]; then
  saw_ps=0
  for arg in "$@"; do
    case $arg in
      --abort-on-container-exit|--exit-code-from)
        printf '%s\n' stopped > "${LEWO_POSTGRES_STATE:?}"
        ;;
      ps) saw_ps=1 ;;
    esac
  done
  if [ "$saw_ps" -eq 1 ]; then
    if [ "${LEWO_ONESHOT_PS:-one}" = multi ]; then
      printf '%s\n' abc123 def456
    else
      printf '%s\n' "${LEWO_ONESHOT_CID:?}"
    fi
  fi
  exit 0
fi
exit 1
EOF
chmod 755 "$tmp/docker"

run_fake_oneshot() {
  local service=$1 status=$2 ps_mode=${3:-one}
  : >"$tmp/docker-log"
  printf '%s\n' running >"$tmp/pg-state"
  env PATH="$tmp:$PATH" \
    LEWO_DOCKER_LOG="$tmp/docker-log" \
    LEWO_POSTGRES_STATE="$tmp/pg-state" \
    LEWO_ONESHOT_STATUS="$status" \
    LEWO_ONESHOT_CID=abc123 \
    LEWO_ONESHOT_PS="$ps_mode" \
    bash -c 'source "$1"; run_oneshot "$2"' bash "$step" "$service"
}

run_fake_oneshot migrate 0
grep -q -F 'up -d --no-deps --force-recreate migrate' "$tmp/docker-log" \
  || fail "migrate did not run without dependencies"
[[ "$(cat "$tmp/pg-state")" == running ]] || fail "migrate stopped postgres"
if grep -E 'abort-on-container-exit|exit-code-from|compose (stop|down|kill|rm)' "$tmp/docker-log"; then
  fail "migrate command stops another container"
fi

run_fake_oneshot catalogue-import 0
grep -q -F 'up -d --no-deps --force-recreate catalogue-import' "$tmp/docker-log" \
  || fail "catalogue-import did not run without dependencies"
[[ "$(cat "$tmp/pg-state")" == running ]] || fail "catalogue-import stopped postgres"

set +e
run_fake_oneshot login-roles 7
status=$?
set -e
[[ "$status" -eq 7 ]] || fail "one-shot exit status was discarded"
[[ "$(cat "$tmp/pg-state")" == running ]] || fail "failed one-shot stopped postgres"

expect_fail "one-shot container" env PATH="$tmp:$PATH" \
  LEWO_DOCKER_LOG="$tmp/docker-log" \
  LEWO_POSTGRES_STATE="$tmp/pg-state" \
  LEWO_ONESHOT_STATUS=0 \
  LEWO_ONESHOT_CID=abc123 \
  LEWO_ONESHOT_PS=multi \
  bash -c 'source "$1"; run_oneshot migrate' bash "$step"
[[ "$(cat "$tmp/pg-state")" == running ]] || fail "ambiguous one-shot stopped postgres"

# Closed preview settings from secrets/preview.env (feature 033, FR-008).
run_preview() {
  env -u LEWO_PREVIEW_LOGIN -u LEWO_PREVIEW_PASSWORD_SHA256 bash -c '
    source "$1"
    secrets=$2
    load_preview
    printf "login=%s\nhash=%s\n" "${LEWO_PREVIEW_LOGIN-unset}" "${LEWO_PREVIEW_PASSWORD_SHA256-unset}"
  ' bash "$step" "$1"
}
preview_hash=$(printf 'b%.0s' {1..64})
mkdir -p "$tmp/preview-missing" "$tmp/preview-valid" "$tmp/preview-invalid"

run_preview "$tmp/preview-missing" >"$tmp/preview-out" || fail "missing preview file"
grep -qx 'login=unset' "$tmp/preview-out" || fail "missing preview file set the login"
grep -qx 'hash=unset' "$tmp/preview-out" || fail "missing preview file set the hash"

printf 'LEWO_PREVIEW_LOGIN=guest\nLEWO_PREVIEW_PASSWORD_SHA256=%s\n' "$preview_hash" \
  >"$tmp/preview-valid/preview.env"
run_preview "$tmp/preview-valid" >"$tmp/preview-out" || fail "valid preview file"
grep -qx 'login=guest' "$tmp/preview-out" || fail "valid preview login"
grep -qx "hash=$preview_hash" "$tmp/preview-out" || fail "valid preview hash"

for record in \
  "LEWO_PREVIEW_LOGIN=guest\nLEWO_PREVIEW_PASSWORD_SHA256=${preview_hash^^}" \
  "LEWO_PREVIEW_LOGIN=guest\nLEWO_PREVIEW_PASSWORD_SHA256=${preview_hash%b}" \
  "LEWO_PREVIEW_LOGIN=guest" \
  "LEWO_PREVIEW_LOGIN=gu est\nLEWO_PREVIEW_PASSWORD_SHA256=$preview_hash" \
  "LEWO_PREVIEW_LOGIN=guest\nLEWO_PREVIEW_PASSWORD_SHA256=$preview_hash\nLEWO_OTHER=guest"; do
  printf "$record\n" >"$tmp/preview-invalid/preview.env"
  expect_fail "preview record" run_preview "$tmp/preview-invalid"
  if grep -q -e guest -e "$preview_hash" -e "${preview_hash^^}" "$tmp/err"; then
    fail "preview error printed a value"
  fi
done
rm "$tmp/preview-invalid/preview.env"
ln -s "$tmp/preview-valid/preview.env" "$tmp/preview-invalid/preview.env"
expect_fail "preview record" run_preview "$tmp/preview-invalid"

if [[ ! -e /srv/apps/lewo-isolated-test/deploy/isolated-test/compose.yaml ]]; then
  expect_fail "supplied compose resource is missing" \
    env LEWO_ISOLATED_IMAGE_DIGEST="$digest" \
    bash "$role/files/compose-step.sh" up
fi

cat >"$tmp/nginx" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "${LEWO_NGINX_LOG:?}"
if [ "$1" = "-t" ]; then
  exit "${LEWO_NGINX_TEST_STATUS:?}"
fi
if [ "$1" = "-s" ]; then
  echo reload >> "${LEWO_NGINX_LOG:?}"
fi
exit 0
EOF
chmod 755 "$tmp/nginx"

run_nginx() {
  env PATH="$tmp:$PATH" LEWO_NGINX_LOG="$tmp/nginx-log" LEWO_NGINX_TEST_STATUS="$1" \
    bash "$role/files/nginx-reload.sh"
}

: >"$tmp/nginx-log"
expect_fail "nginx -t failed; not reloading" run_nginx 1
if grep -q reload "$tmp/nginx-log"; then
  fail "failed configuration test reloaded nginx"
fi
grep -q -- '-t' "$tmp/nginx-log" || fail "configuration test was not run"

: >"$tmp/nginx-log"
run_nginx 0 | grep -q 'nginx reloaded' || fail "successful test did not reload"
grep -q reload "$tmp/nginx-log" || fail "reload marker"
# The test line is recorded before the reload line.
awk 'NR==1 && $1 != "-t" { exit 1 }' "$tmp/nginx-log" || fail "reload ran before the test"

cat >"$tmp/curl" <<'EOF'
#!/bin/sh
last=
for arg in "$@"; do
  last=$arg
done
printf '%s\n' "$*" >> "${LEWO_CURL_LOG:?}"
case $last in
  */live) printf '%s' "${LIVE_CODE:-200}" ;;
  */ready) printf '%s' "${READY_CODE:-200}" ;;
  *) exit 1 ;;
esac
EOF
chmod 755 "$tmp/curl"

run_health() {
  env PATH="$tmp:$PATH" LEWO_CURL_LOG="$tmp/curl-log" LIVE_CODE="$1" READY_CODE="$2" \
    bash "$role/files/direct-health.sh"
}

: >"$tmp/curl-log"
expect_fail "direct health" run_health 302 200
if grep -q /ready "$tmp/curl-log"; then
  fail "readiness ran after liveness was not HTTP 200"
fi
if grep -q -- '--location' "$tmp/curl-log" || grep -q ' -L ' "$tmp/curl-log"; then
  fail "redirect was followed"
fi

: >"$tmp/curl-log"
run_health 200 200 | grep -q 'direct health ok' || fail "direct health"
grep -q /live "$tmp/curl-log" || fail "liveness"
grep -q /ready "$tmp/curl-log" || fail "readiness"

echo "isolated release checks passed"
