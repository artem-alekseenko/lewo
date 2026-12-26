# Constitution review

Feature 031, FR-005. This file compares each principle and each rule section of the constitution 2.0.0
(`.specify/memory/constitution.md`) with the present state of the repository on 2026-12-26 (revision `e8492b40`). The result is a list
for the owner. **The constitution does not change here.** A proposal below becomes valid only through an amendment that the owner
approves, with a new version and a last-amended date (Governance).

Exact new text is proposed only where a principle describes something other than a decision the owner has recorded. A principle that the
product does not meet yet, but whose text agrees with the owner's decisions, gets no new text; its gap is listed instead.

**Result.** On 2026-12-26 the owner accepted P1, kept native clients as a later requirement (Q1), allowed client-owned vocabulary and
learning screens (Q2), had the experiment design written into the onboarding module (ONB-038 to ONB-041) and accepted the retention of L2
knowledge. [ADR 0011](../../docs/adr/0011-constitution-3-0-0.md) and constitution 3.0.0 record this. The text below is the review before it.

## Statuses

- **Met**: the repository does what the rule says, with the evidence named.
- **Partly met**: part of the rule is built, the rest is listed as a gap.
- **Not met**: the rule applies now and nothing in the repository meets it.
- **Not applicable now**: the thing the rule governs does not exist yet; the reason is named.

## Recorded owner decisions used

| Source | Decisions |
|---|---|
| [`docs/product-gap-analysis.md`](../../docs/product-gap-analysis.md) section 0, 2026-12-19 and 2026-12-20 | D1 terms `Lexeme`/`Sense`/`Concept`; D2 AI will serve users, with a privacy update per capability; D3 teachers and classes deferred, groups adults only; D4 no storage layer is kept forever; D5 no Redis; D6/D8 order 018 vocabulary, then the review loop, then AI; D7 shared knowledge base |
| [ADR 0004](../../docs/adr/0004-first-dictionary-source.md) "Owner decisions (2026-12-20)" | One local dictionary source; records stored as `candidate` and shown to all users; Microsoft Translator deferred as AI; deterministic combining, an LLM judge may come later |
| [020 spec](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/020-lexical-frequency/spec.md) scope and clarifications, 2026-12-21 and 2026-12-22 | Ekavian Serbian in both scripts; no AI; no human linguistic check in this or any later feature; an ambiguous WordNet link stays unresolved, no person and no LLM decides |
| [030 spec](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/030-three-language-catalogue/spec.md) D1 to D6, 2026-12-25 | Only English, Russian and Serbian; one file holds the list; other languages removed |
| [031 spec](spec.md) D1 to D5, L1 to L3, FR-014, FR-015, 2026-12-26 | Databases recreated; git history kept; old specifications leave the tree after coverage; no Arabic or Hebrew interface; the orchestrator is reduced and changed directly, outside campaigns |
| [`AGENTS.md`](../../AGENTS.md) and [`docs/github-actions-minutes.md`](../../docs/github-actions-minutes.md) | Product tasks through Temporal; small direct orchestrator fixes without Spec Kit features; full suites only on manual CI dispatch before a release |

Feature designs, such as the client-owned vocabulary screen of the [018 spec](https://github.com/artem-alekseenko/lewo/blob/before-031-baseline/specs/018-vocabulary-core/spec.md), are not owner decisions in
this list: a design chosen in a specification or plan is compared with the principles, not used to change them.

## Summary

| Rule | Status | New text proposed |
|---|---|---|
| I. Domain Model First | Partly met | No |
| II. Contract-First Development with TypeSpec | Met | No |
| III. Semantic Backend-Driven UI | Partly met | No; question Q2 |
| IV. Experimentation from the First Release | Partly met | No |
| V. Modular Architecture | Met | No |
| VI. Deterministic Learning Core | Not applicable now | No |
| VII. AI Is an Untrusted External Dependency | Not applicable now | No |
| VIII. Offline-First and Idempotent Operations | Partly met | No |
| IX. Security, Privacy, and Child Safety | Partly met | No |
| X. Observability and Cost Accountability | Partly met | No |
| XI. Testing Is Part of the Feature | Met | No |
| XII. Container-First Delivery | Partly met | No |
| XIII. Accessibility, Localization, and Native Platforms | Partly met | No; question Q1 |
| XIV. Simplicity and Measurable Decisions | Met | No |
| XV. Storage-First Knowledge Acquisition | Partly met | No |
| XVI. Shared Learning Is Explicit | Not applicable now | No |
| Specification Requirements | Met | No |
| Delivery and Compliance | Met | No |
| Governance | Partly met | Yes, P1 |

## Principles

### I. Domain Model First — Partly met

Evidence:

- `Lexeme`, `Sense`, `Concept` and `LearningUnit` are separate types and tables: KNO-002, KNO-004 in
  [`knowledge.md`](../../docs/specification/knowledge.md), LRN-004 in [`learning.md`](../../docs/specification/learning.md), schemas
  `knowledge` and `learning`. A sense refers to exactly one lexeme and one concept (KNO-004).
- A lexeme belongs to one catalogue language; only `en`, `ru` and `sr` are accepted (KNO-003).
- A learning unit refers to exactly one concept; it is `ready` exactly when every language of its set has a selected sense of that
  concept (LRN-004, LRN-005).
- Subject types `word`, `expression` and `grammar_pattern` exist in the schema; `grammar_pattern` is never produced (KNO-002).
- Knowledge is shared and holds no user column; deleting learning data changes no knowledge row (KNO-001).

Gaps: `Review`, `Probe`, `SkillState` and `ReviewSchedule` exist in no table, type or route, and no field holds a usage example
([`README.md`](../../docs/specification/README.md), "Not built", Knowledge and Learning).

Owner decisions: D1, D7 and D6/D8 of 2026-12-19 agree with the principle; the review loop is the next planned stage. No new text.

### II. Contract-First Development with TypeSpec — Met

Evidence:

- The three external contracts have TypeSpec sources pinned at 1.19.0: `contracts/onboarding` (ONB-001, including the onboarding event
  envelope), `contracts/account-policy` and `contracts/vocabulary` (LRN-001).
- Generated OpenAPI and JSON Schema files are committed and never edited by hand (ONB-002, LRN-001).
- `scripts/contracts/verify-generated.sh` regenerates them and fails on drift and on untracked output; CI runs it (`.github/workflows/ci.yml`,
  step at line 155; OPS-034).
- Breaking changes need a new major; the onboarding contract major is `v1` (ONB-003).
- Database schemas are SQL migrations, not TypeSpec (`backend/migrations/`).

Owner decisions: none differ. No new text.

### III. Semantic Backend-Driven UI — Partly met

Evidence for onboarding:

- The backend decides sections, order, component types, variants, section data and declarative actions (ONB-007), from closed, versioned
  allowlists (ONB-008), without executable code, markup, URLs or platform view classes (ONB-009).
- Clients report contract major, platform, schema versions and supported components (ONB-013); unknown optional sections are skipped
  (ONB-016); every required section has a fallback the client supports (ONB-015).
- Feature flag, eligibility and assignment are decided by the backend (ONB-022, ONB-026, ONB-027).

Gap: the vocabulary pages (`web/src/features/vocabulary`) compose sections, order and components in the client from the data API of
`contracts/vocabulary`; the backend sends no screen document for them. This is the design of feature 018 ("Screen Contract Restrictions:
N/A. 018 uses a client-owned screen over a data API", `specs/018-vocabulary-core/spec.md`; its plan marks the backend-driven UI gate N/A),
and the feature runs on lewo.app. The backend still owns the rules and data the page shows: normalization, meaning order, missing
languages, status, limits, errors and attribution, and whether the routes exist at all (LRN-002). The principle requires the backend to
own screen structure for these pages as well, so they do not meet it.

Owner decisions: no recorded owner decision covers screen ownership. D6/D8 set the dictionary source and the order of work, not who
composes the screen, and the gap analysis suggests reusing the backend-driven onboarding screens for study screens
([`docs/product-gap-analysis.md`](../../docs/product-gap-analysis.md) section 2). No new text is proposed.

**Q2. Question for the owner**: should the vocabulary pages, and later study screens, become backend-driven screens as Principle III
requires, or should client-owned screens over a data API be allowed? In the second case Principle III needs an amendment that the owner
words; until then the vocabulary pages stay a gap.

### IV. Experimentation from the First Release — Partly met

Evidence:

- The feature `language-profile-onboarding-enabled` and the experiment `language-profile-onboarding-layout` are separate rows of separate
  tables (ONB-022).
- Assignment is deterministic by SHA-256 bucket and sticky for experiment version `1` (ONB-023, ONB-026); it is not exposure (ONB-029).
  Exposure counts only after the client reports the rendered variant, once per user, experiment and version (ONB-029, ONB-030).
- Variants, assignment unit, adult-only population, decision thresholds and the protection stop are rules ONB-023, ONB-026, ONB-027,
  ONB-036 and ONB-037. No child can be assigned (ONB-027).
- The experiment is seeded `draft` and nothing in the product starts it (ONB-024).

Gaps:

- The hypothesis, the primary metric in words, the full guardrail list and the exclusion rules are written only in
  `specs/001-language-profile-onboarding/spec.md`, section "Experiment Impact". [`onboarding.md`](../../docs/specification/onboarding.md)
  has the thresholds (ONB-036) but not the hypothesis. When the old specifications leave the tree (D3), the current specification no
  longer states every field the principle requires. Before that deletion, or before the experiment is started, the owner may want these
  fields written into the onboarding module.
- The activation conditions, a regression record, reading snapshots, A/A fixtures and the move to `ended` are not built (README "Not
  built", Onboarding). The queued exposure retry is not used by the composed client (WEB-008,
  [D-006](coverage/differences.md)).

Owner decisions: none differ. No new text.

### V. Modular Architecture — Met

Evidence:

- One Rust process; each domain module is its own crate (LPR-021) and owns one schema with its own runtime role (LPR-022, OPS-007).
- There is no broker, cache server, scheduler or second deployable (OPS-003).
- `learning` depends neither on `knowledge` nor on `language_profile` and reaches them through public interfaces (LRN-004).
- Boundaries are enforced by tests: `backend/crates/lewo_tests/tests/architecture_module_boundaries.rs` (including
  `architecture_domain_repository_is_framework_free`), `architecture_schema_sql_boundaries.rs`, `architecture_composition_boundaries.rs`;
  CI runs the `architecture_` tests (`.github/workflows/ci.yml`, line 186).
- Firebase types stay in the Firebase adapter (IDA-007).

Owner decisions: D5 (no Redis) agrees. No new text.

### VI. Deterministic Learning Core — Not applicable now

Reason: no review, review schedule, probe, skill state or correctness evaluation exists (README "Not built", Learning). The only learning
rule is the derived unit status, which is deterministic (LRN-005), and every unit records its creation in server time (LRN-004).

Owner decisions: D6/D8 plan the review loop after 018. The principle needs no change before that feature.

### VII. AI Is an Untrusted External Dependency — Not applicable now

Reason: the product calls no AI or paid media service (OPS-021), enforced by `deploy/scripts/verify-zero-ai-media.py`; the knowledge
configuration refuses a `machine_learned` source (KNO-007), and combining is deterministic code (KNO-014).

Owner decisions compared:

- D2 (AI will serve users) and ADR 0004 (an LLM judge may come later) agree with the principle.
- 020 forbids human linguistic checks in any later feature. The principle does not require a human; an automatic acceptance rule must
  cite a versioned evaluation dataset with numeric limits. A later AI feature therefore has to build that dataset without human
  linguistic labels, for example from approved dictionary sources. This is a constraint for that feature, not a difference in the text.

No new text.

### VIII. Offline-First and Idempotent Operations — Partly met

Evidence:

- Every user operation has a client-generated identifier: profile mutations use a UUIDv4 `OperationId` (WEB-005, LPR-018); vocabulary
  saves, confirms and deletes carry a UUID operation identifier (LRN-008). An exact retry returns the stored result (LPR-013, LRN-008,
  ONB-012, ONB-034).
- Vocabulary operations wait in a per-account IndexedDB queue with bounded retry and a seven-day limit in estimated server time (LRN-023).
- An open onboarding page survives a lost connection (WEB-002); conflicts use the observed version (LPR-014).
- Canonical ordering and expiry use server time: server creation times (LRN-004), the seven-day operation expiry (LPR-018) and the signed
  timing anchor (ONB-031).

Gaps:

- Onboarding cannot start offline from the stored document ([D-004](coverage/differences.md)); the document expiry is not checked before a
  mutation ([D-002](coverage/differences.md)).
- A failed exposure is not queued ([D-006](coverage/differences.md)).
- The vocabulary queue is not purged on sign-out or account switch ([D-013](coverage/differences.md)).

Owner decisions: none differ; the differences above wait for the owner's answers. No new text.

### IX. Security, Privacy, and Child Safety — Partly met

Evidence:

- Least privilege: one runtime role per module schema, settings refuse shared roles (OPS-007); containers run as non-root (OPS-001).
- Secrets: the secret scan covers repository and image and fails on any unexcepted finding (OPS-044, `deploy/scripts/secret-scan.sh`,
  `.github/workflows/check-image.yml` line 147); stand passwords are operator files not mounted into containers (OPS-027).
- Input validation: token, body and envelope ceilings (OPS-008) and contract bounds.
- Authentication (IDA-001 to IDA-006), ownership from the authenticated user (IDA-016), rate limits (OPS-009), audit records (OPS-011) and
  redaction (OPS-012).
- No table stores voice, AI prompts, passwords, parent or teacher links or payment data (OPS-015); no child access exists.

Gaps:

- Data export and deletion are written as module contributions (OPS-013, OPS-014, LRN-020) but no route, command or worker calls them, so
  no owner can obtain an export or deletion, and the 30-day and 90-day deadlines are not enforced (README "Not built").
- No approved Terms of Service or Privacy Notice is published (POL-001).

Owner decisions: D2 (a privacy update per AI capability) and D3 (teachers and classes deferred, adult groups first) agree with the
principle. No new text.

### X. Observability and Cost Accountability — Partly met

Evidence:

- Structured JSON logs with request correlation, OTLP traces and metrics through a pinned collector (OPS-016, OPS-002).
- Metric labels come from a closed list; user, session, operation and trace identifiers are never labels (OPS-018).
- Measured: request latency and errors, worker backlog and outcomes, retries and fallbacks, experiment assignment and exposure,
  synchronization failures (OPS-017).
- No paid operation exists (OPS-021); the projected cost envelope is checked (OPS-022).

Gaps:

- The collector exports only to its debug output and no alert reaches a person (OPS-019).
- AI tokens and cost, generated-content rejection and review outcomes cannot be measured because AI and reviews do not exist.
- The cost of the running service is not measured (OPS-022).

Owner decisions: none differ. No new text.

### XI. Testing Is Part of the Feature — Met

Evidence:

- Every specification carries a "Test Strategy" section mapping test types to requirements and failure modes, with reasons for omitted
  types; it is mandatory in the preset template (`tooling/speckit/lewo-preset/templates/spec-template.md`). Example: the strategy table of
  [`spec.md`](spec.md).
- Kept requirements of the old specifications name existing test evidence in the coverage table, checked by
  `backend/crates/lewo_tests/tests/specification_coverage.rs`.
- Backup restore is tested by `deploy/scripts/restore-test.sh` (OPS-024); migration and database tests run in the Rust suite.

Owner decisions: none differ. No new text.

### XII. Container-First Delivery — Partly met

Evidence:

- One multi-stage image (`deploy/Containerfile`); its final stage is distroless and runs as user 65532 with a read-only filesystem in
  Compose (OPS-001, OPS-039, OPS-040).
- Graceful shutdown, `/live` and `/ready` (OPS-004, OPS-005); structured configuration through `LEWO_*` settings.
- `deploy/compose.yaml` builds the same image for local runs and integration tests, with digest-pinned PostgreSQL and collector (OPS-002,
  OPS-046). Firebase is replaced only by the test composition (OPS-032).
- Production uses image digests: the candidate is built per pull request and promoted by digest (OPS-049 to OPS-054).
- Migrations are explicit: only the separate program `migrate` applies them (OPS-006).

Gaps:

- Backups of the lewo.app database are not configured in this repository (OPS-024). The database recreation of D1 depends on the backup and
  the way back of the runbook of FR-009, which is not written yet.

Owner decisions: D1 replaces applied migrations once; [ADR 0001](adrs/0001-initial-schemas.md) records it and FM-003 names the way back.
This agrees with "compatible with the documented deployment and rollback procedure" once the runbook exists. No new text.

### XIII. Accessibility, Localization, and Native Platforms — Partly met

Evidence:

- Accessibility is an acceptance requirement: axe-core rules, keyboard operation, focus and accessible names (WEB-012 to WEB-015).
- Language identifiers and writing systems: catalogue options keep direction, script and region (LPR-011); `sr-Cyrl` and `sr-Latn` meet
  through the match key (KNO-003).
- Text direction stays a contract field; the interface is `en`, left to right (ONB-019, ONB-020, WEB-018).
- Unicode normalization: NFC text and normalized forms (WEB-017, KNO-003). Pluralization and number formatting follow the presentation
  locale (WEB-019).

Gaps:

- Only the web client exists (WEB-001); no Android or iOS client is built.
- No feature handles pronunciation yet.
- Browser acceptance fails two flows and has no Safari run; no screen-reader run is recorded (WEB-020,
  [D-008](coverage/differences.md)).

Owner decisions: 030 D1 (three languages) and 031 D4 (no Arabic or Hebrew interface) agree: the principle requires that direction is
addressed, not that right-to-left texts exist. No recorded owner decision removes Android and iOS, so no new text is proposed.

**Q1. Question for the owner**: do native Android and iOS clients stay a requirement of the product? If not, Principle XIII needs an
amendment that the owner words; until then they stay a gap.

### XIV. Simplicity and Measurable Decisions — Met

Evidence:

- No microservice, event streaming platform, Kubernetes or cache server is used by the product (OPS-003); PostgreSQL is the only durable
  store (LPR-022).
- Decisions that change module boundaries, data owners, providers and trust boundaries have ADRs in [`docs/adr/`](../../docs/adr/README.md)
  (0001 to 0010); the schema replacement of this feature has [ADR 0001](adrs/0001-initial-schemas.md).
- Every feature specification follows the Specification Requirements (see below).

Owner decisions: D5 (no Redis) and L1 (the orchestrator is reduced, not rewritten) agree. No new text.

### XV. Storage-First Knowledge Acquisition — Partly met

Evidence:

- A lookup reads the knowledge base first and asks sources only for what is missing (KNO-011); a lookup makes no outgoing network call
  (KNO-008).
- Each source declares licence and storage permission; a `transient` source is refused (KNO-006, KNO-007).
- Results are stored with provenance per confirming source before the response (KNO-012, KNO-016); records stay `candidate` and are not
  served as canonical (KNO-005).
- Retention per layer is recorded in [ADR 0003](../../docs/adr/0003-storage-first-acquisition-and-provenance.md) section 7: L0 previous
  versions deleted (KNO-018), L1 lookup records kept 60 days (KNO-019), L2 records kept while a source confirms them (KNO-020).

Gaps:

- The quota ledger is not cleaned ([D-010](coverage/differences.md)); the only source has no quota, so the ledger stays empty.
- L2 knowledge has a revalidation rule tied to source activation (ADR 0003 section 8, KNO-020) but no time period. The principle accepts
  "a retention period and a revalidation or removal rule"; the owner may confirm that a record kept while its source confirms it is not
  "indefinite" in the sense of D4.

Owner decisions: D4, D7 and ADR 0004 (candidates shown to all users) agree with the principle. No new text.

### XVI. Shared Learning Is Explicit — Not applicable now

Reason: no table, route or page shares a vocabulary or progress with another user or group, and no group role exists (README "Not built",
Product).

Owner decisions: D3 (adult groups first, teachers deferred) agrees. No new text.

## Rule sections

### Specification Requirements — Met

Evidence: the preset template makes every listed section mandatory (`tooling/speckit/lewo-preset/templates/spec-template.md`), and the
recent specifications carry each section with a reason where it does not apply, for example [`spec.md`](spec.md) (acceptance criteria,
failure modes FM-001 to FM-006, security, offline, compatibility, observability, cost, migration and test strategy). The 031 specification
states its domain invariant DM-001.

Owner decisions: none differ. No new text. Note: [`docs/specification/`](../../docs/specification/README.md) is the current product
specification of FR-002, not a feature specification; the list applies to the feature that changes it.

### Delivery and Compliance — Met

Evidence:

- Plans perform the Constitution Check before research and after design, for example [`plan.md`](plan.md) "Constitution Check".
- Tasks trace to requirements: each task of [`tasks.md`](tasks.md) names its FR, FM or AC identifiers and validation.
- CI verifies contract generation, module boundaries and the Rust and web suites in the manual full run (OPS-034), container configuration
  and secret scanning in the image checks of every pull request (OPS-033, OPS-042 to OPS-046), and the migration tests within the Rust
  suite.

Owner decisions: the full suites run only on manual dispatch, before a release (`AGENTS.md`, `docs/github-actions-minutes.md`). The rule
says that CI verifies these controls, not that every pull request runs them, so the text agrees. No new text.

### Governance — Partly met

Evidence: specifications, plans and tasks record constitution compliance (plan "Constitution Check", preset templates); the constitution
is the highest authority above [`docs/specification/`](../../docs/specification/README.md) and the ADRs (README "Authority"). Old
specifications leave the tree only after the coverage table is accepted, and git history keeps them (D2, D3, FR-001).

Difference from a recorded decision: the constitution "governs all specifications, plans, tasks, implementation, and review" and requires
tasks to trace to specification requirements. The owner decided that the development orchestrator is changed directly: "Small, direct
fixes to the orchestrator (`agent-orchestration/`, `.agent/`) are allowed ... without SpecKit features, without running them through
Temporal" (`AGENTS.md`), and "Changes of the orchestrator are made directly" (FR-014). Such a change has no specification, plan or task.

**P1. Proposed text** — add as a new paragraph of Governance after its first paragraph:

> The development tooling of the repository, namely the development orchestrator in `agent-orchestration/` and the agent policies in
> `.agent/`, is not part of the product. A small direct change to it MAY be made without a specification, plan or task set when the
> repository workflow in `AGENTS.md` allows it. Such a change MUST still keep secrets out of source control (Principle IX) and MUST carry
> focused tests (Principle XI).

Suggested version change: MINOR (a new governance clause; existing artifacts stay compliant).

## Items for the owner

1. P1: accept, reword or reject the clause for development tooling (Governance).
2. Q1: native Android and iOS clients (Principle XIII).
3. Q2: backend-driven or client-owned vocabulary and study screens (Principle III).
4. Before the old specifications are deleted: whether the hypothesis and the other experiment fields of 001 are written into the onboarding
   module (Principle IV).
5. Whether L2 knowledge kept while a source confirms it meets D4 (Principle XV).

An accepted proposal is applied by one amendment of `.specify/memory/constitution.md` with its rationale, impact, semantic version and
ratification date, after the owner's explicit approval (Governance). It is not part of the campaign of 031.
