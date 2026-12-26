# Current specification

This directory describes the product rules that are valid now, one file per module. It is being written by feature
[031](../../specs/031-current-state-baseline/spec.md); until the owner accepts its coverage table the old specifications under
`specs/` stay the authority.

## Modules

| Module | Prefix | File |
|---|---|---|
| Identity and access | `IDA` | `identity-and-access.md` |
| Account policy | `POL` | `account-policy.md` |
| Language profile | `LPR` | `language-profile.md` |
| Onboarding | `ONB` | `onboarding.md` |
| Knowledge | `KNO` | `knowledge.md` |
| Learning | `LRN` | `learning.md` |
| Web client | `WEB` | `web-client.md` |
| Delivery and operation | `OPS` | `delivery-and-operation.md` |
| Development process | `DEV` | `development-process.md` |

## Identifiers

A requirement has the identifier `<prefix>-<number>`, states one checkable rule and carries no task number. Behaviour that is not
built is listed only under "Not built" in this file.

The coverage of each old specification is in
[`specs/031-current-state-baseline/coverage/`](../../specs/031-current-state-baseline/coverage/), checked by
`backend/crates/lewo_tests/tests/specification_coverage.rs`.
