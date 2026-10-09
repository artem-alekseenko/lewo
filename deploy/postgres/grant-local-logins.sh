#!/bin/sh
# Local Compose LOGIN membership after reviewed migrations (T050 / T285 / T022).
#
# Capability roles are NOLOGIN and are created by the migrate binary. This
# script creates independent LOGIN members and grants CONNECT. The account-policy
# runtime LOGIN is a member of lewo_account_policy_runtime only. The admin LOGIN
# is a member of lewo_account_policy_admin only. It does not print credentials.

set -eu

: "${LEWO_IDENTITY_ACCESS_PASSWORD:?LEWO_IDENTITY_ACCESS_PASSWORD must be set}"
: "${LEWO_LANGUAGE_PROFILE_PASSWORD:?LEWO_LANGUAGE_PROFILE_PASSWORD must be set}"
: "${LEWO_ONBOARDING_PASSWORD:?LEWO_ONBOARDING_PASSWORD must be set}"
: "${LEWO_CATALOGUE_PUBLISH_PASSWORD:?LEWO_CATALOGUE_PUBLISH_PASSWORD must be set}"
: "${LEWO_ACCOUNT_POLICY_PASSWORD:?LEWO_ACCOUNT_POLICY_PASSWORD must be set}"
: "${LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD:?LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD must be set}"

psql -v ON_ERROR_STOP=1 \
    -v identity_pw="${LEWO_IDENTITY_ACCESS_PASSWORD}" \
    -v profile_pw="${LEWO_LANGUAGE_PROFILE_PASSWORD}" \
    -v onboarding_pw="${LEWO_ONBOARDING_PASSWORD}" \
    -v publisher_pw="${LEWO_CATALOGUE_PUBLISH_PASSWORD}" \
    -v account_policy_pw="${LEWO_ACCOUNT_POLICY_PASSWORD}" \
    -v account_policy_admin_pw="${LEWO_ACCOUNT_POLICY_ADMIN_PASSWORD}" \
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

SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_account_policy_runtime_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_account_policy_runtime_login LOGIN PASSWORD %L IN ROLE lewo_account_policy_runtime',
        :'account_policy_pw'
    )
END
\gexec

SELECT CASE
    WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_account_policy_admin_login')
        THEN 'SELECT 1'
    ELSE format(
        'CREATE ROLE lewo_account_policy_admin_login LOGIN PASSWORD %L IN ROLE lewo_account_policy_admin',
        :'account_policy_admin_pw'
    )
END
\gexec

GRANT lewo_identity_access TO lewo_identity_access_login;
GRANT lewo_language_profile TO lewo_language_profile_login;
GRANT lewo_onboarding TO lewo_onboarding_login;
GRANT lewo_catalogue_publisher TO lewo_catalogue_publisher_login;
GRANT lewo_account_policy_runtime TO lewo_account_policy_runtime_login;
GRANT lewo_account_policy_admin TO lewo_account_policy_admin_login;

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
SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_account_policy_runtime_login',
    current_database()
)
\gexec
SELECT format(
    'GRANT CONNECT ON DATABASE %I TO lewo_account_policy_admin_login',
    current_database()
)
\gexec
SQL
