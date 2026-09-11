-- Time-based onboarding retention least-privilege grants (Phase 22 / T265).
--
-- Account deletion (4008) remains owner-scoped and does not expire rows by time.
-- Scheduled cleanup may delete 90-day analytics/dedup rows already DELETE-granted
-- in 4008, plus audit facts whose `occurred_at` is past the configured
-- security-audit horizon and analysis snapshots whose `expires_at` has elapsed.
-- Application SQL supplies those predicates and a bounded LIMIT. Bounded deletes
-- use SELECT+DELETE only; this migration does not grant UPDATE. Append-only
-- tables stay non-updatable. Feature and experiment configuration stay
-- non-deletable here.

GRANT DELETE
    ON onboarding.onboarding_audit_records
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.experiment_analysis_snapshots
    TO lewo_onboarding;
