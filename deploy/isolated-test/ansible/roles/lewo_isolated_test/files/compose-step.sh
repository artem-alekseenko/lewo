#!/usr/bin/env bash
# Run one docker compose step for the isolated stand.
# Password files stay on disk. Their values are exported for Compose
# interpolation and are not printed.
set -euo pipefail

root=/srv/apps/lewo-isolated-test
secrets=$root/secrets
compose=$root/deploy/isolated-test/compose.yaml

refuse_digest() {
  local digest=${LEWO_ISOLATED_IMAGE_DIGEST:-}
  if [[ ! "$digest" =~ ^[0-9a-f]{64}$ ]]; then
    echo "image digest" >&2
    exit 1
  fi
}

load_passwords() {
  local name file raw value
  local names=(
    LEWO_POSTGRES_PASSWORD
    LEWO_IDENTITY_ACCESS_PASSWORD
    LEWO_LANGUAGE_PROFILE_PASSWORD
    LEWO_ONBOARDING_PASSWORD
    LEWO_CATALOGUE_PUBLISH_PASSWORD
    LEWO_ACCOUNT_POLICY_PASSWORD
    LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD
  )
  for name in "${names[@]}"; do
    file=$secrets/$name
    [[ -f "$file" && ! -L "$file" ]] || {
      echo "password record" >&2
      exit 1
    }
    raw=$(<"$file")
    raw=${raw%$'\n'}
    case $raw in
      "$name"=*) value=${raw#"$name"=} ;;
      *)
        echo "password record" >&2
        exit 1
        ;;
    esac
    if [[ ! "$value" =~ ^[0-9a-f]+$ ]]; then
      echo "password value" >&2
      exit 1
    fi
    export "$name=$value"
  done
  export LEWO_KEY_MATERIAL_DIR=$secrets/keys
}

# Optional vocabulary settings, one NAME=value per line. Without the file the
# vocabulary stays off.
load_vocabulary() {
  local file=$secrets/vocabulary.env name value
  [[ -e "$file" || -L "$file" ]] || return 0
  [[ -f "$file" && ! -L "$file" ]] || {
    echo "vocabulary record" >&2
    exit 1
  }
  while IFS='=' read -r name value || [[ -n "$name" ]]; do
    case $name in
      LEWO_VOCABULARY_ENABLED)
        [[ "$value" == true || "$value" == false ]] ;;
      LEWO_DATABASE_KNOWLEDGE_IMPORT_URL|LEWO_DATABASE_KNOWLEDGE_URL|LEWO_DATABASE_LEARNING_URL)
        [[ "$value" =~ ^postgres://[a-z_]+:[0-9a-f]+@postgres:5432/lewo$ ]] ;;
      *) false ;;
    esac || {
      echo "vocabulary record" >&2
      exit 1
    }
    export "$name=$value"
  done < "$file"
}

# Optional closed preview, one NAME=value per line. Without the file the
# preview stays off; with it both settings are required. Values are not printed.
load_preview() {
  local file=$secrets/preview.env name value
  [[ -e "$file" || -L "$file" ]] || return 0
  [[ -f "$file" && ! -L "$file" ]] || {
    echo "preview record" >&2
    exit 1
  }
  while IFS='=' read -r name value || [[ -n "$name" ]]; do
    case $name in
      LEWO_PREVIEW_LOGIN)
        [[ "$value" =~ ^[A-Za-z0-9._@-]{1,64}$ ]] ;;
      LEWO_PREVIEW_PASSWORD_SHA256)
        [[ "$value" =~ ^[0-9a-f]{64}$ ]] ;;
      *) false ;;
    esac || {
      echo "preview record" >&2
      exit 1
    }
    export "$name=$value"
  done < "$file"
  [[ -n "${LEWO_PREVIEW_LOGIN:-}" && -n "${LEWO_PREVIEW_PASSWORD_SHA256:-}" ]] || {
    echo "preview record" >&2
    exit 1
  }
}

# docker wait prints the container status and exits 0. Ansible must see
# the container status, including a non-zero migration or import failure.
finish_oneshot() {
  local code=$1
  if [[ ! "$code" =~ ^[0-9]+$ ]]; then
    echo "one-shot exit" >&2
    exit 1
  fi
  exit "$code"
}

# Run one one-shot service without stopping containers that are already up.
# Compose's abort-on-exit option, including the form implied by selecting a
# service exit status, stops every container started in that invocation.
# That includes postgres and any one-shot dependency that exits because it
# has already completed.
run_oneshot() {
  local service=${1:-} cid code
  case $# in
    1) ;;
    *)
      echo "one-shot service" >&2
      exit 1
      ;;
  esac
  case $service in
    migrate|login-roles|catalogue-import) ;;
    *)
      echo "one-shot service" >&2
      exit 1
      ;;
  esac
  docker compose -f "$compose" up -d --no-deps --force-recreate "$service"
  cid=$(docker compose -f "$compose" ps -aq "$service")
  if [[ ! "$cid" =~ ^[0-9a-f]+$ ]]; then
    echo "one-shot container" >&2
    exit 1
  fi
  code=$(docker wait "$cid")
  finish_oneshot "$code"
}

main() {
  refuse_digest
  [[ -f "$compose" && ! -L "$compose" ]] || {
    echo "supplied compose resource is missing" >&2
    exit 1
  }
  load_passwords
  load_vocabulary
  load_preview
  cd "$root/deploy/isolated-test"
  if [[ ${1:-} == oneshot ]]; then
    shift
    run_oneshot "$@"
  fi
  exec docker compose -f "$compose" "$@"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
