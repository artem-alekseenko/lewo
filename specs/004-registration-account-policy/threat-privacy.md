# Threat and privacy analysis

Consent records require separate review (Constitution IX).
Forged UID → verified extension only; bare token → independent policy/evidence gate;
email takeover → existing-provider proof and explicit linking, no internal merge;
crash → durable revision; concurrent stale grant → principal lock, monotonic revision and
re-evaluation; failed withdrawal provisioning → protected-request policy gate;
role escalation → separate grants/no foreign schemas; missing legal approval → fail closed.

No DOB, persisted raw UID/email, IP/fingerprint evidence, auth payload logs, offline consent,
analytics initialization or marketing delivery. Digests remain personal data. Export is
owner-scoped and excludes secrets; deletion removes/de-identifies active data within 30
days, backups within 90, security audits retain 365 days under central controls. Actual
evidence retention/processing/cookie inventories/controller/contact/legal approval remain
owner gates; no compliance claim. Test two-owner rights, role denials, captured output,
browser storage, token/linking negatives and every crash boundary.
