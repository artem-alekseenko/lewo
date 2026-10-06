# Capacity latency evidence

- Task: T317
- Feature: `001-language-profile-onboarding`
- Recorded at: 2026-10-06T13:03:59Z
- Scenario: 25 concurrent authenticated onboarding sessions
- k6 image: `grafana/k6:2.1.0` at the digest pinned in `deploy/compose.yaml`
- Docker server: 29.8.1
- Host: Linux 6.18.40.1-microsoft-standard-WSL2 x86_64
- Raw summary: `artifacts/capacity/k6-summary.json`
- Raw summary SHA-256:
  `1d34e0add52712a1f7e994469db6a6c7bdaeaaf160f3a61d7dbe7330ce7bb44c`

## Result

| Gate | Required | Measured | Verdict |
| --- | --- | --- | --- |
| Completed sessions | 25 | 25 | pass |
| Checks | 100% | 200/200 (100%) | pass |
| Failed HTTP requests | 0% | 0/127 (0%) | pass |
| Interactive latency p95 | < 2000 ms | 273.6 ms | pass |
| Terminal save latency p99 | < 2000 ms | 39.52 ms | pass |

**Overall: PASS.** The exact parser output was:

```text
parse-k6-thresholds OK: onboarding_interactive p(95)=273.6ms; onboarding_save p(99)=39.52ms (gates: interactive p95 < 2000ms, save p99 < 2000ms)
```

## Commands and runtime fixture

The application ran as the single-replica Compose topology. Twenty-five distinct
ephemeral Firebase identities were created by the non-production fixture and
provisioned through the feature-gated policy application boundary. Bearer tokens,
service-account material, database credentials, and identity subjects were not
written to this report or the raw k6 summary.

The tested command path was:

```bash
export LEWO_K6_BEARER_TOKENS_FILE=/tmp/lewo-k6-tokens.txt
export LEWO_K6_SUMMARY_DIR="$PWD/deploy/k6/outgoing"
deploy/scripts/run-k6.sh
python3 deploy/scripts/parse-k6-thresholds.py deploy/k6/outgoing/k6-summary.json
```

Local ignored environment files supplied the Firebase and Compose credentials.
`run-k6.sh` verified 25 distinct tokens without logging them, started the topology,
required direct HTTP 200 responses from `/live` and `/ready`, and ran the pinned
scenario without HTTP debug logging.

## Capacity correction proven by the run

An initial diagnostic run exposed the default SQLx pool size of five: concurrent
requests waited about five seconds for a connection, eight HTTP requests failed,
and only 17 sessions completed. The Compose app now defaults
`LEWO_DATABASE_MAX_CONNECTIONS` to 25, matching the approved concurrency while
remaining operator-overridable. The final run above recreated the app with that
setting and passed all thresholds.

## Cleanup

After the final measurement, the trusted cleanup hook moved all temporary policy
principals to deleted/denied state, Firebase Admin reported zero `lewo-k6-*`
users, and both the local bearer-token file and identity manifest were absent.
No test identity or bearer token remains usable.
