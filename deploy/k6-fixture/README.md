# k6 identity fixture

This is a non-production-only helper for the 25-owner capacity test. It uses
Firebase Admin credentials to create ephemeral Firebase Auth users, exchanges a
custom token for each identity into a Firebase ID token, and writes those tokens
to a private token file suitable for `deploy/scripts/run-k6.sh`.

It does **not** write `identity_access` tables directly. The feature-gated
non-production Policy Principal Provisioning Boundary is an explicit executable hook:

```bash
export LEWO_K6_POLICY_PROVISION_COMMAND="$PWD/deploy/k6-fixture/provision-policy-principals.sh"
```

The hook receives `provision --input MANIFEST` and `cleanup --input MANIFEST`.
The manifest contains the non-secret Firebase issuer and the 25 test subjects;
it contains no bearer, custom, refresh, or service-account token. The hook
calls the `identity_access` application port in a separate load-profile container,
sets active/allowed/satisfied policy state, and exits zero only when all identities
are ready. Cleanup moves the fixture principals to a deleted/denied state through
the same port.

## Required local configuration

Copy the tracked template once. The resulting `k6.env` is ignored by Git:

```bash
cp deploy/k6-fixture/k6.env.example deploy/k6-fixture/k6.env
source deploy/k6-fixture/k6.env
```

The template already uses `lewo-test` consistently as the Firebase Project ID
for `LEWO_FIREBASE_PROJECT_ID` and `VITE_FIREBASE_PROJECT_ID`. Replace only
the `REPLACE_*` values and the service-account path with values from that same
Firebase project.

If an existing local Compose PostgreSQL volume and its stopped containers are
being reused, recover their matching passwords and key mount without printing
them:

```bash
node deploy/k6-fixture/recover-local-runtime-config.mjs
```

This creates `~/.config/lewo-secrets/lewo-k6-runtime.env` with mode `0600`.
The local `k6.env` sources it so Compose sees the same credentials that created
the persisted volume. If the old temporary HMAC directory no longer exists, the
helper creates fresh local-only HMAC files under the same secrets directory.
The command refuses to overwrite an existing env file or key-material directory.

Equivalent manual setup:

```bash
export GOOGLE_APPLICATION_CREDENTIALS=/absolute/path/to/nonprod-service-account.json
export LEWO_FIREBASE_PROJECT_ID=your-nonprod-project
export LEWO_K6_FIREBASE_WEB_API_KEY=your-project-web-api-key
export LEWO_K6_POLICY_PROVISION_COMMAND="$PWD/deploy/k6-fixture/provision-policy-principals.sh"
```

Prepare tokens without exposing them in shell arguments:

```bash
node deploy/k6-fixture/k6-identity-fixture.mjs prepare \
  --token-file /secure/tmp/lewo-k6-tokens.txt \
  --manifest-file /secure/tmp/lewo-k6-identities.json

export LEWO_K6_BEARER_TOKENS_FILE=/secure/tmp/lewo-k6-tokens.txt
export LEWO_K6_SUMMARY_DIR="$PWD/deploy/k6/outgoing"
deploy/scripts/run-k6.sh
python3 deploy/scripts/parse-k6-thresholds.py deploy/k6/outgoing/k6-summary.json

node deploy/k6-fixture/k6-identity-fixture.mjs cleanup \
  --manifest-file /secure/tmp/lewo-k6-identities.json
```

`cleanup` deletes the fixture users, invokes the trusted producer's cleanup
hook, and removes the token file recorded in the fixture manifest. If cleanup
reports a Firebase deletion failure, retain the manifest and resolve that
failure rather than assuming the identities disappeared.

The fixture creates both generated files with mode `0600`, then uses `setfacl`
to grant read access to the exact container that consumes each one: Linux UID
`65532` for the non-secret identity manifest and UID `12345` for the bearer
token file. Keep their parent directory traversable by those UIDs (for example,
grant an execute-only ACL on the directory); do not relax either file to be
world-readable. Pass `--token-reader-uid` only when the k6 Compose service uses
a different fixed UID.

Use a Firebase project dedicated to testing. Never use real-user accounts, put
the service-account JSON or generated token file in the repository, or invoke
k6 with `--http-debug`.
