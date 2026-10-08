# Local validation and future operator handoff

Use root Rust 1.97.1 and Node 24.18.0. Generate new contracts; run backend workspace tests,
architecture/migration/role tests and web unit/typecheck/localization/browser tests.
Database tests use isolated local PostgreSQL 18.4 only. Fixtures never approve production
legal documents. Check cutoff ±1µs/exact; all entitlement/evidence states, concurrent sync,
port failure/recovery, browser keyboard/linking and zero sensitive persistence.

Admin requires LEWO_DATABASE_ACCOUNT_POLICY_ADMIN_URL, protected digest key path and
operator ID. HTTP runtime must never receive admin URL. Supported commands:

```text
account_policy_admin open-beta status
account_policy_admin open-beta set-end --ends-at 2026-12-30T21:00:00Z --reason initial-policy
account_policy_admin grant --firebase-uid UID --starts-at RFC3339 --ends-at RFC3339 --reason TEXT
account_policy_admin grant --firebase-uid UID --starts-at RFC3339 --indefinite --reason TEXT
account_policy_admin revoke --firebase-uid UID --reason TEXT
account_policy_admin status --firebase-uid UID
```

UID arguments never printed/logged; operators must protect shell history. No implicit
duration. Next verified sync/product request refreshes; persisted decision ≤240s bounds
idle-client authorization below 300s. Beta/legal/entitlements never runtime environment.

Production gates remain closed: approved legal/controller/contact/retention, operator
convention, lifecycle UX, support email, OAuth publication and actual provider/browser
evidence. A new immutable RC is required; T297 is stale. No deployment/VPS/Vault/DNS/TLS/
Ansible/push/config-cherryserver changes; preserve historical records.
