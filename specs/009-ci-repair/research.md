# Baseline evidence

- `contracts-rust-web` passed on `a619473`. Focused account-policy builds emitted 12 unused-import and dead-code warnings in `identity_access`. The all-feature Clippy gate passed. Gate the declarations that are only used in tests or with explicit support features.
- `dependency-advisories` reported 19 RustSec findings. The existing RSA exception covered one. The reported minimum patched versions for independent transitive updates were `quinn-proto 0.11.19`, `quinn-udp 0.5.16`, `rustls 0.23.46`, `rustls-webpki 0.103.16`, `url 2.5.9`, `ctutils 0.4.4`, and `webpki-root-certs 1.0.10`. Verify exact compatible versions and policy against the registry and advisory database at execution.
- `sqlx-sqlite 0.9.0` caps `libsqlite3-sys` below the reported patched `0.39.0`. `elliptic-curve 0.13.8` requires `crypto-bigint 0.5`, below the reported patched `0.7.6`. Prefer a supported parent upgrade or removal of a genuinely unused feature. Confirm resolved copies and compatibility on the actual lockfile.
- Quickstart discovery flagged six collisions in the `auth_`, `identity_`, and `owner_export_` groups. Retain intentional suite membership and every assertion. Keep strict discovery.
- Trivy reported seven findings in the current pinned Debian runtime. They affect `libssl3`, `libc6`, `ca-certificates`, and `tzdata`. A candidate image must pass the existing scanner before its new digest is accepted.

Evidence is in [Actions run 46128979788](https://github.com/artem-alekseenko/lewo/actions/runs/46128979788).
