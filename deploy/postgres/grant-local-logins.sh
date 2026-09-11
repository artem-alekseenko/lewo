#!/bin/sh
# Local Compose LOGIN membership after reviewed migrations (T050 / T285).
#
# Capability roles are NOLOGIN and are created by the migrate binary. This
# script creates independent LOGIN members and grants CONNECT. It does not
# print credentials.

set -eu

: "${LEWO_IDENTITY_ACCESS_PASSWORD:?LEWO_IDENTITY_ACCESS_PASSWORD must be set}"
: "${LEWO_LANGUAGE_PROFILE_PASSWORD:?LEWO_LANGUAGE_PROFILE_PASSWORD must be set}"
: "${LEWO_ONBOARDING_PASSWORD:?LEWO_ONBOARDING_PASSWORD must be set}"
: "${LEWO_CATALOGUE_PUBLISH_PASSWORD:?LEWO_CATALOGUE_PUBLISH_PASSWORD must be set}"

psql -v ON_ERROR_STOP=1 \
    -v identity_pw="${LEWO_IDENTITY_ACCESS_PASSWORD}" \
    -v profile_pw="${LEWO_LANGUAGE_PROFILE_PASSWORD}" \
    -v onboarding_pw="${LEWO_ONBOARDING_PASSWORD}" \
    -v publisher_pw="${LEWO_CATALOGUE_PUBLISH_PASSWORD}" \
    <<'SQL'
SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_identity_access_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_identity_access_login LOGIN PASSWORD %L IN ROLE lewo_identity_access',
        :'identity_pw'
    )
END
\gexec

SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_language_profile_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_language_profile_login LOGIN PASSWORD %L IN ROLE lewo_language_profile',
        :'profile_pw'
    )
END
\gexec

SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_onboarding_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_onboarding_login LOGIN PASSWORD %L IN ROLE lewo_onboarding',
        :'onboarding_pw'
    )
END
\gexec

SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_catalogue_publisher_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_catalogue_publisher_login LOGIN PASSWORD %L IN ROLE lewo_catalogue_publisher',
        :'publisher_pw'
    )
END
\gexec

GRANT lewo_identity_access TO lewo_identity_access_login;
GRANT lewo_language_profile TO lewo_language_profile_login;
GRANT lewo_onboarding TO lewo_onboarding_login;
GRANT lewo_catalogue_publisher TO lewo_catalogue_publisher_login;

SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_identity_access_login',
    current_database()
)
\gexec
SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_language_profile_login',
    current_database()
)
\gexec
SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_onboarding_login',
    current_database()
)
\gexec
SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_catalogue_publisher_login',
    current_database()
)
\gexec
SQL
