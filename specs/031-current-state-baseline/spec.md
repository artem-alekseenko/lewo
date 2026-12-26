# Feature Specification: Current State Baseline

**Feature Branch**: `031-current-state-baseline` (the draft is written on `claude/project-thread-6dvdo8`)

**Created**: 2026-12-26

**Status**: Approved for execution. The owner gave decisions D1 to D5, confirmed limits L1 and L2 and approved the campaign on 2026-12-26.
Limit L3 was not put to the owner separately.
Every step on a deployed database, every release and every deletion of local Temporal data needs a separate approval

**Input**: Owner request of 2026-12-26. LEWO starts again from its present state: databases are created as they are after all migrations,
the attempt to support more languages is not visible, and the constitution and the specification record what is valid now. The same applies
to the Temporal development orchestrator. The owner also asked whether this helps development or is excessive.

**Normative sources**: Constitution 2.0.0; ADRs 0001 to 0004; specifications 001 to 030 until FR-004 replaces them.

## Background

Counted on revision `cc87f126`:

| Area | Present state |
|------|---------------|
| Migrations | 44 files in 7 directories. Some add columns to tables of earlier files; two require empty tables; 6001 seeds 14 languages that 6014 drops |
| Specifications | 23 directories, 585 files. The contracts of 001, 004 and 018 are inputs of the build and the tests |
| Agent policies | `.agent/policy-set.json` names 001 as the feature specification, plan and data model |
| Languages | The catalogue holds English, Russian and Serbian. Onboarding screens still have texts in Arabic and Hebrew |
| Orchestrator | 76,574 lines of source and 74,359 lines of tests, with branches that replay campaigns of earlier versions |
| Local orchestrator data | 34 GB |

Reading old material is a small part of the work of an agent. In 16 recorded interactive sessions `specs/` gave about 21% of the text
returned by tools, mostly from the features being built at that time, and migrations 3%. The reason for this feature is therefore one valid
source for each rule, not a promise of fewer tokens.

## Owner decisions of 2026-12-26

- **D1. Databases are recreated.** The data of `test.lewo.app` and `lewo.app` may be erased. Accounts on `lewo.app` are counted first.
- **D2. Git history stays.** No commit is rewritten.
- **D3. Old specifications and reports leave the tree** after the new specification is proven to record the present state in full.
- **D4. Arabic and Hebrew leave the interface.**
- **D5. The orchestrator starts again from its present state.**

## Limits

- **L1.** The orchestrator is reduced, not rewritten.
- **L2.** References to old tasks and requirements in code comments are not cleaned in one pass. They resolve through the tag of FR-001
  and go when a file is changed for another reason.
- **L3.** Product behaviour does not change except for D4.

## Scope

**In scope**: initial schemas; recreation of both databases; the current specification; the constitution review; the move of contracts;
removal of old specifications and `artifacts/` reports; interface locales; reduction of the orchestrator; reset of its local data.

**Out of scope**: rewriting git history; new product features; new languages; a Russian interface of the onboarding screens; a new
orchestrator; the mechanism of catalogue versions; dictionary import rules.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - The present state is written in one place (Priority: P1)

The owner or an agent that starts a feature reads one current specification and finds every valid rule. No earlier feature has to be read.

**Why this priority**: Deleting the old specifications is safe only after this.

**Independent Test**: Take every requirement identifier of the old specifications and find its row in the coverage table.

**Acceptance Scenarios**:

1. **Given** a requirement of an old specification, **When** its row is read, **Then** the row says `kept`, `replaced` or `not valid`, and
   names the new requirement or the reason.
2. **Given** a `kept` requirement, **When** its evidence is opened, **Then** a test or a place in the code shows the behaviour.
3. **Given** the old text and the code disagree, **When** the row is written, **Then** the difference is listed for the owner and is not
   resolved silently.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: 100% of the requirement, invariant and accepted ADR identifiers of 001 to 030 have exactly one row. Specifications
  without identifiers have one row for each normative statement.
- **AC-US1-002**: 100% of the `kept` rows name existing evidence.
- **AC-US1-003**: No old specification is deleted while a row is open or a difference waits for the owner.

---

### User Story 2 - A new database is created in its present form (Priority: P1)

An operator creates an empty database and gets the present schema from one initial file per module.

**Why this priority**: The recreation of both environments depends on it.

**Independent Test**: Build one database from the 44 files and one from the new files and compare them.

**Acceptance Scenarios**:

1. **Given** an empty PostgreSQL 19 cluster, **When** the migration step runs, **Then** the schema, grants, roles and seeded rows equal those
   of the old files, except for the listed differences.
2. **Given** a database with the old migration ledger, **When** the new image runs its migration step, **Then** it stops without a change.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: The comparison covers tables, column types and defaults, constraints, indexes, functions, triggers, owners, grants, role
  attributes, search paths and seeded rows, and reports 0 differences outside the list of FR-007.
- **AC-US2-002**: A second run applies 0 migrations.

---

### User Story 3 - Both environments run on new databases (Priority: P1)

After the owner's approval `test.lewo.app` and then `lewo.app` run on a recreated database with the dictionary loaded.

**Independent Test**: Follow the runbook on the test stand and run its checks.

**Why this priority**: The new image does not start on the old databases.

**Acceptance Scenarios**:

1. **Given** the approval for one environment, **When** the database is recreated, **Then** a backup exists and was restored in a trial
   before anything was erased.
2. **Given** `lewo.app` holds at least one account, **When** the accounts are counted, **Then** the count goes to the owner before the erasure.
3. **Given** a recreated database, **When** the dictionary is imported, activated and ranked, **Then** the report equals the `r6` report of 030.

**Measurable Acceptance Criteria**:

- **AC-US3-001**: `/ready` returns 200 and the open beta ends on 2027-12-30T21:00:00Z in both environments.
- **AC-US3-002**: The query `language-leftovers.sql` returns 0 in every row.

---

### User Story 4 - The orchestrator holds only what campaigns use (Priority: P2)

A campaign runs as today, without code for campaigns of earlier versions, for a server deployment that was never applied, or for the task
format of 001.

**Why this priority**: The product can be reset without it.

**Independent Test**: Run a small real campaign to a commit on the reduced orchestrator.

**Acceptance Scenarios**:

1. **Given** no campaign is running, **When** the reduced orchestrator starts on empty Temporal data, **Then** a two-task campaign is
   accepted and committed.
2. **Given** a running or paused campaign, **When** the reset is requested, **Then** it is refused and nothing is deleted.

**Measurable Acceptance Criteria**:

- **AC-US4-001**: The source has no `patched(` call and no path of `specs/001-language-profile-onboarding`.
- **AC-US4-002**: Pause, resume, restart, review correction, commit and usage accounting keep their tests, and these pass.
- **AC-US4-003**: Incidents, follow-ups and the model profile are byte-identical after the reset.

---

### User Story 5 - The interface has no Arabic or Hebrew (Priority: P2)

**Why this priority**: D4, independent of the other stories.

**Independent Test**: Request an onboarding screen with the locale `ar`.

**Acceptance Scenarios**:

1. **Given** a client that asks for `ar` or `he`, **When** the screen is shown, **Then** it uses English texts, left to right.

**Measurable Acceptance Criteria**:

- **AC-US5-001**: No product source file holds interface texts in `ar` or `he` or lists them as interface locales. Allowed in tests: a refused
  locale, right-to-left content, contract fixtures, made-up catalogues and raw dictionary fixtures.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001 Return point.** Before the first deletion the tag `before-031-baseline` marks the last revision with the old files. Pushing the
  tag needs the owner's approval.
- **FR-002 Current specification.** One directory describes the valid product rules by module: identity and access, account policy,
  language profile, onboarding, knowledge, learning, web client, delivery and operation, development process. Requirements have stable identifiers without task
  numbers. It states what is not built yet and does not present it as working.
- **FR-003 Coverage table.** The table of User Story 1 is made before any deletion and stays in the feature directory until the owner
  accepts it.
- **FR-004 Replacement.** After the acceptance the current specification and the accepted ADRs are the only product authority. Valid ADRs of
  the features move to `docs/adr/` with new numbers and a list of old names. Policies, `AGENTS.md` and Spec Kit guidance point there.
- **FR-005 Constitution.** Each principle is compared with the present state. The result is a list for the owner. The constitution changes
  only by an amendment that the owner approves, with a new version.
- **FR-006 Contracts.** TypeSpec sources, generated files and fixtures of 001, 004 and 018 move to one contract directory outside `specs/`.
  Generated bytes and the wire format do not change. The image build, CI and tests read the new paths.
- **FR-007 Initial schemas.** Each module has one initial migration; roles and grants follow the tables they name. Allowed differences from
  the old result are the order of columns, comments, the migration ledger and the seeded end of the open beta, which becomes
  2027-12-30T21:00:00Z. The catalogue version stays 2 so that the pinned values of the release receiver stay valid.
- **FR-008 Old transitions.** Tests whose only subject is a step between old migrations or a previous image are deleted. A test of a
  constraint, a right or a behaviour that still exists is kept.
- **FR-009 Recreation.** A Russian runbook covers backup, trial restore, count of accounts, erasure, creation, login roles, catalogue,
  dictionary, frequency data, test documents of the stand, checks and the way back.
- **FR-010 Interface locales.** Presentation texts exist in `en` only. An unsupported requested locale falls back to `en`. Text direction
  stays a field of the contract.
- **FR-011 Orchestrator code.** Removed: replay branches and fixtures of earlier versions, old schema versions that no current producer
  writes, the task format of 001, and the server deployment with its lifecycle code. Kept: everything a present campaign uses, checked by
  imports and by the campaign of AC-US4-001.
- **FR-012 Orchestrator data.** The reset command lists what it deletes and keeps, refuses while a campaign is not finished, and needs the
  owner's approval of that list. Unaccepted work is first saved in `wip/` branches.
- **FR-013 Reports.** Files of `artifacts/` that code or CI reads or writes keep their path. The others are deleted.
- **FR-014 Execution.** Product tasks run through Temporal. Changes of the orchestrator are made directly, because it must not replace itself
  during a campaign, and start after the product campaign has ended. The old specifications are deleted in one separate commit after the
  owner accepts the coverage table.
- **FR-015 No new replay branches.** The orchestrator is changed only while no campaign is running or paused, so a change needs no
  `patched(` branch. `AGENTS.md` states this rule.

### Key Entities

- **Coverage row**: old identifier, state, new identifier or reason, evidence.
- **Initial migration**: the present schema of one module.

## Domain Model Impact *(mandatory)*

**Affected Concepts**: N/A, no concept, field or state changes.

**Invariants**:

- **DM-001**: Every domain invariant of the old specifications that the code enforces today is enforced after this feature.

**Learning Subject Impact**: N/A, unchanged.

**LearningUnit Readiness**: N/A, unchanged.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-001 | The new image meets an old database | The migration step stops | Nothing changes | Recreate by the runbook | Maintenance page |
| FM-002 | The trial restore of the backup fails | The erasure does not start | The old database stays | Make a new backup | None |
| FM-003 | The new environment fails its checks | The previous image and the restored backup are started together | Data as of the backup | Repeat after a fix | Maintenance page |
| FM-004 | The comparison finds an unlisted difference | The initial schema is not accepted | No database is touched | Correct the file | None |
| FM-005 | An old requirement has no evidence in the code | It is listed for the owner | Old files stay | The owner decides | None |
| FM-006 | The reduced orchestrator fails its trial campaign | The previous revision is used | Incidents, follow-ups and profile stay | Fix and repeat | None |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: The web client, unchanged.

**Canonical Contract Sources**: The TypeSpec sources of 001, 004 and 018 at the path of FR-006.

**Schema and Consumer Versions**: Unchanged.

**Breaking Change Policy**: N/A, the wire format does not change.

**Generated Artifacts**: Moved, with the same bytes.

**Backend Ownership**: Unchanged.

**Client Ownership**: Unchanged except for the removed texts.

**Screen Contract Restrictions**: Unchanged.

**Client Capabilities and Fallbacks**: Unchanged.

## Offline Behavior *(mandatory)*

**Available Offline**: Unchanged.

**Operation Identity and Idempotency**: Unchanged. Operations of erased accounts cannot be replayed into a new database.

**Synchronization and Conflicts**: A client with a session of an erased account goes through sign-in and onboarding again.

**Cache and Expiration**: The checks of the stand include a browser that holds data of the erased account.

**Time Source**: Unchanged.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: Role attributes and grants are part of AC-US2-001. No role gains a right.

**Ownership and Input Validation**: Unchanged.

**Abuse Controls**: Unchanged.

**Data Rights**: The erasure removes accounts, saved words, consent records and marks of deleted identities. Encrypted backups keep them until
their existing retention ends. The runbook states that an old backup is not restored into the new environment except by FM-003.

**Child, Parent, and Teacher Access**: N/A, no such access exists.

**Separate Child Threat and Privacy Analyses**: N/A, no child data is added or read.

**Voice and Generated Content**: N/A, none exists.

**AI Prompt Data**: N/A, no AI in the product path.

## Observability Requirements *(mandatory)*

**Structured Logs**: Unchanged.

**Metrics**: Unchanged.

**Distributed Traces**: Unchanged.

**Required Outcomes**: The runbook records the result of each step and check.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A, no product AI.

**AI Stages and Schemas**: N/A, no product AI.

**Canonical Data Boundary**: N/A, no product AI.

**Pre-Judge Checks**: N/A, no product AI.

**Evaluation Gate**: N/A, no product AI.

**Operation Records**: N/A, no product AI.

**Provider Replacement**: N/A, no product AI.

**Paid-Operation Attribution**: Internal operation, for the development agents only.

**Cost Budget**: No new service. A dictionary import keeps the limits of its runbook, 60 minutes and 3 GiB.

## Experiment Impact *(mandatory)*

**Feature Flags**: Seeded values stay as they are.

**Experiment**: The seeded onboarding experiment stays in `draft`; the release receiver requires this row.

**Assignment and Exposure**: Unchanged.

**Child Safety Review**: N/A, no experiment is started.

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: Web.

**Accessibility**: Unchanged. Tests of keyboard, focus and names stay.

**Language and Locale**: Onboarding texts in `en`. Product languages stay `en`, `ru`, `sr`, `sr-Cyrl` and `sr-Latn`.

**Native Behavior**: N/A, no native client.

**Acceptance and Test Links**: AC-US5-001.

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| FR-003, AC-US1-001, AC-US1-002 | Script | identifiers of the old specifications | no missing or repeated row; evidence paths exist |
| FR-007, AC-US2-001, FM-004 | Database comparison | databases from the old and the new files | 0 unlisted differences |
| FM-001 | Migration | a database with the old ledger | the step stops; the schema is unchanged |
| FR-006 | Contract | generated files and fixtures | same bytes; builds and contract tests pass |
| FR-008, DM-001 | Full Rust and web suites | the branch | pass; each deleted test is listed with its reason |
| FR-009, FM-002, FM-003 | Backup and restore | the test stand | trial restore and the way back are done once |
| FR-010 | Web unit and route | requested `ar`, `he` | English text, `ltr` |
| FR-011, AC-US4-002, FM-006 | Orchestrator suites and a trial campaign | two small tasks | accepted and committed |
| FR-012 | Unit | finished, running and paused campaigns | refusal while a campaign is not finished |

**Omitted Test Types**: Load, because no query or index changes. AI evaluation, because there is no product AI.

## Migration Requirements *(mandatory)*

**Data and Content**: No data is moved. The dictionary is imported again from the pinned files.

**Contracts and Clients**: No version changes.

**Deployment**: The test stand first, `lewo.app` after a separate approval. The erasure and the release of the new image are one maintenance
window, because neither image works with the database of the other. Automatic rollback by digest stays closed.

**Required Migration Tests**: AC-US2-001, AC-US2-002 and FM-001.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A question about a valid rule is answered from one directory; 0 documents in the tree contradict it by a superseded rule.
- **SC-002**: The number of migration files falls from 44 to at most 8.
- **SC-003**: 0 requirements are lost: every row of the coverage table is closed before the deletion.
- **SC-004**: Both environments pass their checks on recreated databases.
- **SC-005**: The next feature after this one is built by a campaign without a change of the orchestrator for this reset.

## Assumptions

- Nobody can use `lewo.app` yet, so its maintenance window affects no learner. The count of accounts checks this.
- The owner's extension of the open beta on `lewo.app` is 2027-12-30T21:00:00Z. The value is read there before the erasure.
- The next feature number is 032, so commit identifiers stay unique.
- `config-cherryserver` needs no change for the schemas. If the check of the receiver shows otherwise, the change goes to the owner first.
