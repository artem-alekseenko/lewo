# CI repair verification

Local verification of `009-ci-repair` on 2026-11-28.

| Check | Result |
| --- | --- |
| Rust formatting, locked workspace checks and all-feature Clippy | Passed. Both narrow `identity_access` builds finished without compiler warnings. |
| PostgreSQL and JWT compatibility | PostgreSQL 18.4 SQLx probes and the RS256 probe passed. The migration ordering and JWT issuer mismatch tests passed with the final lockfile. |
| Dependency policy | `cargo deny`, `cargo audit` and production `npm audit` passed. The old RSA exception is gone. The npm development-only advisory report remains informational under the existing policy. |
| Quickstart and web | Quickstart ran all 23 filters. The focused account-policy tests passed. Web type checking and all 705 unit tests passed. |
| Local application image | The build and isolated smoke test passed. PostgreSQL migrations and catalogue import preceded startup. The application ran as UID/GID `65532:65532` and both `/live` and `/ready` responded successfully. |

The tested candidate application image ID was
`sha256:f3ca090185fbd458fc842123da7fa9b0fe541aa18d71ebfb2eed664596eab403`.
The build used this `RUNTIME_IMAGE` candidate:
`gcr.io/distroless/cc-debian13:nonroot@sha256:29ee70762214fe8190cea04ef1c0a84a8365879e047ce8f911ae5a5ab2355fa2`.

On the current Trivy database, the existing Debian 12 base reported seven
findings. The Debian 13 candidate cleared five, retained the two `libc6`
findings, and added two high-severity OpenSSL findings. Debian 13 has no fixed
release for these four findings at the time of verification. The checked-in
runtime pin and reviewed release digest remain in place. T007 and T008 remain
open.

| Debian package | Trivy findings |
| --- | --- |
| `libc6 2.41-12+deb13u5` | [CVE-2026-121758](https://security-tracker.debian.org/tracker/CVE-2026-121758), [CVE-2026-124024](https://security-tracker.debian.org/tracker/CVE-2026-124024) |
| `libssl3t64 3.5.9-1~deb13u1` | [CVE-2026-107494](https://security-tracker.debian.org/tracker/CVE-2026-107494), [CVE-2026-124709](https://security-tracker.debian.org/tracker/CVE-2026-124709) |
