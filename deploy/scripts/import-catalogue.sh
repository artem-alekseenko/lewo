#!/bin/sh

set -eu

migrate_bin=${LEWO_MIGRATE_BIN-/app/migrate}
import_bin=${LEWO_IMPORT_CATALOGUE_BIN-/app/import_catalogue}

validate_executable() {
    executable_kind=$1
    executable_path=$2

    case "$executable_path" in
        /*) ;;
        *)
            printf 'catalogue import wrapper failed: %s path must be absolute\n' \
                "$executable_kind" >&2
            exit 1
            ;;
    esac

    if [ ! -f "$executable_path" ]; then
        printf 'catalogue import wrapper failed: %s executable is missing\n' \
            "$executable_kind" >&2
        exit 1
    fi

    if [ ! -x "$executable_path" ]; then
        printf 'catalogue import wrapper failed: %s file is not executable\n' \
            "$executable_kind" >&2
        exit 1
    fi
}

validate_executable migration "$migrate_bin"
validate_executable catalogue-import "$import_bin"

"$migrate_bin"
exec "$import_bin"
