# Cross-feature architecture decisions

Feature-specific ADRs live in `specs/<feature>/adrs/`. This directory holds decisions
that span several features. Number ADRs sequentially and never renumber them.

ADRs 0005 to 0010 are copies of the feature ADRs whose coverage row in
`specs/031-current-state-baseline/coverage/` is `kept`. Each names its old path in its
header; that file is at the Git tag `before-031-baseline`, as are the ADRs that were not
kept.

| ADR | Title | Old path | Status |
|---|---|---|---|
| [0001](0001-vocabulary-domain-model.md) | Vocabulary domain model | | Accepted |
| [0002](0002-knowledge-and-learning-modules.md) | Knowledge and learning modules | | Accepted |
| [0003](0003-storage-first-acquisition-and-provenance.md) | Storage-first acquisition and provenance | | Accepted; amended by 0009 and 0010 |
| [0004](0004-first-dictionary-source.md) | First dictionary source | | Accepted; amended by ADR 0001 of 030 |
| [0005](0005-modular-monolith-boundaries.md) | Modular monolith boundaries | `specs/001-language-profile-onboarding/adrs/0001-modular-monolith-boundaries.md` | Accepted; amended by 0002 and 0008 |
| [0006](0006-firebase-authentication-trust-boundary.md) | Firebase authentication trust boundary | `specs/001-language-profile-onboarding/adrs/0004-firebase-authentication-trust-boundary.md` | Accepted |
| [0007](0007-account-binding-id.md) | Stable server-issued account binding | `specs/001-language-profile-onboarding/adrs/0007-account-binding-id.md` | Accepted; amended by ADR 0001 of 031 |
| [0008](0008-account-policy-boundary.md) | Owned policy and durable provisioning | `specs/004-registration-account-policy/adrs/0001-account-policy-boundary.md` | Accepted for implementation |
| [0009](0009-frequency-data.md) | Frequency data and derived Serbian Latin | `specs/020-lexical-frequency/adrs/0001-frequency-data.md` | Accepted |
| [0010](0010-lookup-completeness.md) | Stored answer complete only after the source was asked | `specs/021-lexical-frequency-fixes/adrs/0001-lookup-completeness.md` | Accepted |
| [0011](0011-constitution-3-0-0.md) | Constitution 3.0.0 | | Accepted |
