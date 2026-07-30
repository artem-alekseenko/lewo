# Feature Specification: Authenticated Language Profile Onboarding

**Feature Branch**: `main`

**Created**: 2026-07-19

**Status**: Ready for Planning

**Input**: Authenticated backend-driven language profile onboarding with one A/B
experiment.

## Scope

### In Scope

- Resolve a valid external JWT identity to an internal `ProductUser`.
- Create one internal user when product access is allowed and required consent is satisfied.
- Create and change one active, versioned `LanguageSet`.
- Deliver semantic backend-driven onboarding to the web client.
- Assign guided or compact onboarding deterministically.
- Record exposure only after the assigned variant renders.
- Queue one onboarding mutation during temporary disconnection.
- Make that mutation idempotent and account-bound.
- Define accessible and localized web behavior.
- Identify the TypeSpec contract surfaces required by this slice.

### Out of Scope

- Concrete authentication-provider selection or Firebase integration.
- Registration, sign-in UI, password recovery, and token refresh implementation.
- Complete account lifecycle management.
- Data-rights request orchestration or a data-rights service.
- Legal retention-policy management.
- A generalized analytics platform.
- A generalized experimentation platform.
- A generalized offline synchronization platform.
- Multiple queued profile mutations and cross-feature synchronization.
- Parent, teacher, administrator, or child-account management.
- `LearningUnit` creation, persistence, migration, or test fixtures.
- AI generation, image generation, TTS, speech recognition, and pronunciation assessment.
- Billing, subscriptions, and purchased usage limits.
- Android and iOS UI implementation.
- DivKit integration.
- TypeSpec files, emitted contracts, plans, tasks, ADRs, source code, dependencies,
  migrations, Dockerfiles, Compose files, and deployment configuration.

## Product Decisions (Approved)

- **CL-001**: Product limits and data-lifecycle policy:
  - Maximum target-language count: **5**
  - Log retention: **60 days**
  - Trace retention: **14 days**
  - Onboarding analytics and deduplication retention: **90 days**
  - Security-audit retention: **365 days**
  - Active-store deletion deadline: **30 days**
  - Backup deletion deadline: **90 days**
  - Deleted-identity non-rebinding period: **180 days**
  - All retention and deletion periods MUST be centrally configurable (single source of truth for operations).

- **CL-002**: Runtime and support policy:
  - Previous contract-major support window: **180 days**
  - `ScreenDocument` cache lifetime: **24 hours**
  - Operation validity and replay lifetime: **7 days**
  - Exposure-event retry bound: **10 attempts within 7 days** (whichever limit is reached first)
  - Authenticated per-user rate limits: **60 reads, 10 mutations, 60 event submissions** per minute
  - Pre-authentication rate limits: **120 requests per abuse-control scope** per minute
  - Noncritical feature alert thresholds:
    - **5 consecutive synchronization failures** OR
    - **Fallback or errors exceed 5% across 20 attempts in 24 hours**
  - Supported browser window: **latest two stable major releases of Chrome, Edge, Firefox, and Safari**
  - Feature performance workload and latency targets:
    - **95% of screens interactive within 2 seconds**
    - **99% of saves terminal within 2 seconds** at **25 concurrent onboarding sessions**
  - Feature infrastructure budget: **≤ USD 100 per month** at approximately **1,000 first-year users**.

- **CL-003**: Production experiment decision policy:
  - **Do not block release on a production sample gate**.
  - Normal review window: **90 days** after experiment start.
  - Outcome and abandonment measurement window: **24 hours** starting at `canonicalExposureAt`.
  - Require at least **100 valid exposures per variant** before declaring a winner.
  - Compare absolute completion rates with a **two-sided 95% confidence interval**.
  - Declare compact the winner only with **at least 5 percentage points observed uplift** AND **interval lower bound above zero**.
  - Guardrails:
    - Synchronization failures **≤ 2%**
    - Safe fallback **≤ 1%**
    - Compact repeated-validation and abandonment rates **no more than 3 percentage points above guided**
    - **No protection regression** (privacy, consent, security, child-safety, payment, accessibility)
  - Otherwise finish as **inconclusive** with guided as default.

- **CL-004**: Initial eligibility and consent strategy (adult‑only product):
  - **Product Access Eligibility**:
    - Source: Internal persisted policy data (e.g., account status table).
    - Unavailable: **Fail closed** → return `eligibility_unavailable` with `product_access`.
  - **Required Product-Use Consent Status**:
    - Source: Internal persisted policy data.
    - Unavailable: **Fail closed** → return `eligibility_unavailable` with `required_consent`.
  - **Known‑Child Status**:
    - **Not used** – the product is designed for adult users only. All users are treated as not known children.
    - This decision does not affect onboarding or experiment routing.
  - **Adult Experiment Eligibility**:
    - Source: Identity provider claims (e.g., date of birth/age) OR internal age data collected during registration.
    - Unavailable: **Experiment disabled** – user receives guided onboarding without assignment or exposure.
    - Available and confirmed: User is eligible for A/B assignment.
  - Public onboarding requires reliable product-access and required-consent decisions.
  - A/B activation additionally requires reliable adult experiment eligibility.

## Domain Terminology

- **ProductUser**: The internal product identity. It has a product-generated identifier.
- **ExternalIdentity**: The exact trusted issuer and provider-subject pair from a JWT.
- **ExternalIdentityMapping**: The link from one `ExternalIdentity` to one `ProductUser`.
- **Product Access Eligibility**: An independent decision that product access is allowed,
  denied, unknown, or unavailable.
- **Required Product-Use Consent Status**: An independent decision that all required
  product-use consent is satisfied, unsatisfied, unknown, or unavailable.
- **Adult Experiment Eligibility**: An independent decision that the user is a confirmed
  eligible adult, is ineligible, is unknown, or is unavailable.
- **EligibilityDecision**: The provider-neutral set of the three relevant decisions
  (product access, consent, adult eligibility). Known-child status is not used.
- **Eligibility and Consent Boundary**: The provider-neutral application boundary that
  supplies an `EligibilityDecision`. It MAY remain internal to the modular monolith or
  cross a wire boundary. CL-004 selects its initial source and strategy.
- **LanguageOption**: One versioned language catalogue entry. It identifies language,
  script, region, direction, role support, and current support status.
- **LanguageSet**: One immutable version of native, learning, and target language choices.
- **OperationId**: A stable client-generated identifier for one logical profile mutation.
- **ClientCapabilities**: The client's platform, version, supported schemas, components,
  variants, actions, and requested presentation locale.
- **ScreenDocument**: A versioned semantic onboarding document.
- **ExperimentAssignment**: The guided or compact variant assigned for one experiment
  version.
- **Exposure**: The assigned interactive content rendered as defined by FR-EXP-007.
- **Exposure Event**: A client report that an exposure occurred.
- **Counted Exposure**: A server-validated exposure that is eligible for experiment
  analysis.
- **`occurredAt`**: The best available time when the reported event occurred.
- **`receivedAt`**: The server ingestion time for an event.
- **`canonicalExposureAt`**: The server-validated exposure time used by experiment
  analysis.
- **Onboarding Exit**: A typed `onboarding_exited` event caused by an explicit user exit
  after onboarding started and before completion.
- **Experiment Abandonment**: A derived experiment outcome. It is not a client event.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Create the first LanguageSet (Priority: P1)

An authenticated user selects one native language, one learning language, and one or
more target languages. A valid save creates the first active `LanguageSet`.

**Why this priority**: The product needs these language roles before learning can start.

**Independent Test**: Use a valid identity with allowed product access and satisfied
required consent. Run confirmed and unknown adult experiment-eligibility fixtures.
Complete onboarding. Verify one internal user, one mapping, and `LanguageSet` version `1`.

**Acceptance Scenarios**:

1. **Given** valid authentication, allowed product access, and satisfied required consent,
   **When** the identity accesses onboarding for the first time, **Then** the system
   creates one internal user and returns onboarding.
2. **Given** the same external identity, **When** it returns, **Then** the system resolves
   the same internal user.
3. **Given** valid language roles, **When** the user saves, **Then** version `1` becomes
   active.
4. **Given** an invalid token, denied product access, or unsatisfied required consent,
   **When** onboarding is requested, **Then** no profile data is returned or changed.
5. **Given** allowed product access and satisfied required consent but unavailable adult
   experiment eligibility, **When** onboarding is requested, **Then** guided onboarding
   remains available without assignment or exposure.
6. **Given** product-access or required-consent evaluation is unknown or unavailable,
   **When** onboarding is requested, **Then** the request fails closed with a typed result.

**Measurable Acceptance Criteria**:

- **AC-US1-001**: One hundred concurrent first requests for one external identity with
  allowed product access and satisfied required consent create exactly one `ProductUser`
  and one mapping.
- **AC-US1-002**: One hundred repeated requests for that identity resolve the same
  `ProductUserId`.
- **AC-US1-003**: Every valid language-role fixture creates exactly one active version `1`.
- **AC-US1-004**: Every invalid authentication, denied, unknown, or unavailable
  product-access, unsatisfied, unknown, or unavailable required-consent, ownership, and
  language-role fixture returns its specified failure and creates no `LanguageSet`.
- **AC-US1-005**: Every fixture with valid authentication, allowed product access,
  satisfied required consent, and unknown or unavailable adult experiment eligibility
  receives guided onboarding. It creates zero assignments and exposures. A valid save
  MUST create the first `LanguageSet` under FR-LS-002.

---

### User Story 2 - Change the active LanguageSet (Priority: P1)

A returning user changes their language roles. A changed save creates the next version.

**Why this priority**: Users need to change study languages without rewriting history.

**Independent Test**: Start with active version `1`. Save a valid change based on version
`1`. Verify version `2` is active and version `1` is inactive.

**Acceptance Scenarios**:

1. **Given** active version `1`, **When** the owner saves a valid change, **Then** version
   `2` becomes active and version `1` becomes inactive.
2. **Given** unchanged normalized choices, **When** the owner saves, **Then** no new
   version is created.
3. **Given** a stale observed version, **When** a change is submitted, **Then** the system
   returns an explicit version conflict.
4. **Given** an option that became unsupported, **When** the profile is read, **Then** the
   stored version remains unchanged and the current support status is shown.

**Measurable Acceptance Criteria**:

- **AC-US2-001**: Ten thousand sequential valid changes produce strictly increasing
  versions and never more than one active version.
- **AC-US2-002**: One hundred unchanged saves create zero new versions.
- **AC-US2-003**: In 1,000 two-client races from one base version, exactly one distinct
  mutation succeeds and the other receives `language_set_version_conflict`.
- **AC-US2-004**: Catalogue-change fixtures never rewrite a stored `LanguageSet` version.

---

### User Story 3 - Receive experimental backend-driven onboarding (Priority: P1)

A confirmed experiment-eligible adult web user receives guided or compact onboarding
through a compatible semantic `ScreenDocument`. Other users who may use the product
receive guided onboarding without an experiment assignment.

**Why this priority**: Backend-driven delivery and valid experiment measurement are part
of the first release.

**Independent Test**: Use fixed users and client-capability fixtures. Verify compatible
screen delivery, sticky assignment, fallback behavior, and render-time exposure.

**Acceptance Scenarios**:

1. **Given** allowed product access, satisfied required consent, and confirmed adult
   experiment eligibility, **When** a document is requested, **Then** the user receives
   one deterministic guided or compact assignment.
2. **Given** an unknown optional section, **When** the client renders, **Then** it skips
   that section and renders compatible content.
3. **Given** an unsupported required section, **When** a compatible fallback exists,
   **Then** the client renders that fallback.
4. **Given** an assigned document that is only received or cached, **When** no variant is
   rendered, **Then** no exposure is recorded.
5. **Given** an exposure rendered while offline with valid timing evidence, **When** the
   event synchronizes, **Then** the backend derives its `canonicalExposureAt` from that
   evidence.
6. **Given** an offline exposure with unverifiable or out-of-range timing, **When** the
   event synchronizes, **Then** it remains available for diagnostics and is excluded from
   experiment outcomes.
7. **Given** an explicit exit followed by an associated first `LanguageSet` inside the
   outcome window, **When** outcomes are derived, **Then** completion is counted and
   abandonment is not counted.
8. **Given** a user without confirmed adult experiment eligibility whose product access
   and consent requirements are satisfied, **When** a document is requested, **Then**
   guided onboarding is returned without assignment or exposure. (Known-child status is
   not used because the product is adult-only.)

**Measurable Acceptance Criteria**:

- **AC-US3-001**: Every capability fixture receives a mutually supported document or the
  specified safe local fallback.
- **AC-US3-002**: Repeated assignment for every deterministic fixture returns one variant
  for experiment version `1`.
- **AC-US3-003**: Receiving or caching 1,000 assigned documents creates zero exposures.
- **AC-US3-004**: Repeating one valid exposure submission 100 times records one exposure.
- **AC-US3-005**: Every ineligible-adult, unknown-adult, and unavailable-adult fixture with
  allowed product access and satisfied required consent receives compatible guided
  onboarding and creates zero experiment assignments and exposures.
- **AC-US3-006**: Every valid offline timing fixture derives the expected
  `canonicalExposureAt`. No fixture uses `receivedAt` as the offline exposure time only
  because ingestion occurred then. Unverifiable and out-of-range fixtures contribute zero
  experiment outcomes.
- **AC-US3-007**: One hundred exact `onboarding_exited` retries record one exit. An
  associated first `LanguageSet` accepted inside the outcome window produces one
  completion and zero abandonments, even when the exit was recorded earlier.

---

### User Story 4 - Complete onboarding during a temporary disconnection (Priority: P2)

A user completes a compatible cached onboarding screen while disconnected. The client
queues the profile mutation and synchronizes it later.

**Why this priority**: Temporary connectivity loss MUST NOT duplicate or leak a profile.

**Independent Test**: Cache a compatible document. Disconnect. Submit one mutation.
Reconnect and retry it. Verify one logical result.

**Acceptance Scenarios**:

1. **Given** compatible unexpired cached data, **When** connectivity is lost, **Then** the
   user can complete onboarding and queue one mutation.
2. **Given** a committed mutation whose response was lost, **When** the same operation is
   retried before operation expiry, **Then** the original result is returned.
3. **Given** a pending operation for one account, **When** another account signs in,
   **Then** the second account cannot view, submit, or receive its result.
4. **Given** expired authentication, **When** synchronization starts, **Then** it pauses
   until valid authentication resolves the original account.
5. **Given** exposure ingestion is unavailable, **When** a valid profile mutation
   synchronizes, **Then** the mutation completes and the exposure remains queued under the
   approved bounded retry policy (10 attempts / 7 days).

**Measurable Acceptance Criteria**:

- **AC-US4-001**: Every offline fixture queues one mutation with one stable `OperationId`.
- **AC-US4-002**: Before operation expiry, one hundred exact concurrent retries produce
  one logical result and at most one new `LanguageSet` version.
- **AC-US4-003**: Before operation expiry, changed-payload reuse always returns
  `operation_identifier_reused` and changes no profile state. At or after expiry, every
  use returns `operation_expired` and does not create, change, or replay a `LanguageSet`
  result.
- **AC-US4-004**: Every account-switch fixture exposes zero pending values or results to
  the second account.
- **AC-US4-005**: Every exposure-ingestion outage fixture permits a valid profile mutation
  to reach its normal result. Zero such mutations are blocked or rolled back by the
  outage.

---

### User Story 5 - Use accessible and localized web onboarding (Priority: P2)

A web user completes either variant by keyboard or screen reader. Language identity,
writing system, region, direction, and normalization remain explicit.

**Why this priority**: Language onboarding MUST work for assistive technology and diverse
writing systems.

**Independent Test**: Run guided, compact, and safe fallback through the accessibility
and localization matrices.

**Acceptance Scenarios**:

1. **Given** keyboard-only input, **When** the user completes onboarding, **Then** every
   required action is operable without a pointer.
2. **Given** a screen reader, **When** validation fails, **Then** the error and affected
   language role are announced.
3. **Given** a right-to-left presentation locale, **When** onboarding renders, **Then**
   reading order and focus order remain logical.
4. **Given** script or regional variants, **When** choices are saved and reloaded, **Then**
   the same `LanguageOption` identifiers are returned.

**Measurable Acceptance Criteria**:

- **AC-US5-001**: Guided, compact, and fallback flows complete by keyboard with zero
  keyboard traps.
- **AC-US5-002**: Every required control exposes name, role, state, required state, and
  error association in the approved screen-reader matrix.
- **AC-US5-003**: Arabic and Hebrew fixtures preserve expected reading and focus order.
- **AC-US5-004**: Script and region fixtures save and reload the expected option IDs.

## Requirements *(mandatory)*

### Functional Requirements

#### Authentication and Identity

- **FR-AUTH-001**: Every protected request MUST contain one externally issued JWT bearer
  token. FR-SEC-002 defines its size limit.
- **FR-AUTH-002**: The backend MUST validate signature, configured asymmetric algorithm,
  exact issuer, expected audience, expiry, optional not-before time, and non-empty subject.
  Trust configuration and server time MUST be authoritative.
- **FR-AUTH-003**: Missing, expired, and invalid tokens MUST return distinct typed errors.
  No identity mapping or profile operation MAY occur.
- **FR-AUTH-004**: An `ExternalIdentity` MUST use the exact issuer and subject pair.
  `ProductUserId` MUST be product-generated and different from external identifiers.
- **FR-AUTH-005**: First access with allowed product access and satisfied required
  product-use consent MUST atomically create one `ProductUser` and one unique mapping.
  Repeated access MUST resolve that user. Adult experiment eligibility MUST NOT be a
  prerequisite for this behavior.
- **FR-AUTH-006**: The `Eligibility and Consent Boundary` MUST provide product-access,
  required-consent, and adult experiment-eligibility decisions independently.
  Denied product access MUST return `identity_not_mappable`. Unsatisfied required consent
  MUST return `consent_required`. Unknown or unavailable product access or required-consent
  status MUST fail closed before user creation, mapping, profile access, or assignment. It
  MUST return `eligibility_unavailable` with bounded decision kind `product_access` or
  `required_consent`. Unknown or unavailable adult experiment eligibility MUST NOT
  produce this failure; it disables assignment and returns guided onboarding.
  For public outcomes, authentication failures in FR-AUTH-003 take precedence. Product
  access is evaluated next. Required consent is evaluated only after product access is
  allowed. Experiment routing occurs only after required consent is satisfied.
- **FR-AUTH-007**: Public onboarding MUST require a reliable product-access decision and a
  reliable required-consent decision under the approved CL-004 strategy. Production
  experiment activation MUST additionally require a reliable adult experiment-eligibility
  decision. Failure of adult experiment-eligibility evaluation alone MUST disable
  assignment and return guided onboarding. Failure of product-access or required-consent
  evaluation MUST fail closed.
- **FR-AUTH-008**: Disabled and deleted users MUST be denied. Conflicting identity mappings
  MUST produce safe denial, preserve mappings, and emit an audit signal.
- **FR-AUTH-009**: A deleted external identity MUST NOT be rebound to retained old product
  data. The non-rebinding duration is **180 days** per CL-001. Representation is deferred.
- **FR-AUTH-010**: Every profile read and mutation MUST derive ownership from the
  authenticated `ProductUser`. Cross-owner access MUST disclose no profile data.
- **FR-AUTH-011**: Authentication contracts MUST remain provider-neutral. Firebase MAY be
  evaluated during planning but MUST NOT be selected by this specification.

#### LanguageSet Behavior

- **FR-LS-001**: A `LanguageSet` MUST contain one native language, one learning language,
  and at least one target language. The maximum target count is **5** per CL-001.
- **FR-LS-002**: The first valid save MUST create active version `1`. A changed save MUST
  create the next version and make the previous version inactive atomically.
- **FR-LS-003**: A user MUST have at most one active `LanguageSet` after every accepted
  mutation.
- **FR-LS-004**: A save with the same normalized semantic choices MUST return the current
  version with `changed=false` and create no version.
- **FR-LS-005**: A changed save MUST include the active version observed by the client.
  A stale value MUST return `language_set_version_conflict` and change no state.
- **FR-LS-006**: Target languages MUST be compared as a normalized set. Input order MUST
  NOT affect equality, versioning, or idempotency.
- **FR-LS-007**: An empty target set MUST return `target_language_required`. Duplicate
  target option IDs MUST return `duplicate_target_language`.
- **FR-LS-008**: The exact native option MUST NOT also be a target. The learning option MAY
  also be a target. Native and learning options MAY be equal.
- **FR-LS-009**: New versions MUST use catalogue options supported for their selected
  roles. Unknown or unsupported options MUST return `unsupported_language`.
- **FR-LS-010**: A language with required script selection MUST use a script-qualified
  option. Ambiguous input MUST return `writing_system_required`.
- **FR-LS-011**: Supported right-to-left languages and regional variants MUST remain
  distinct. Direction, script, and region metadata MUST be preserved.
- **FR-LS-012**: When an option becomes unsupported, stored versions MUST remain unchanged
  and readable. Reads MUST show its current catalogue support status. New saves MUST
  replace or remove it.

#### ScreenDocument and Compatibility

- **FR-SCR-001**: A `ScreenDocument` MUST declare document version, schema version,
  catalogue version, issue time, expiry, ordered semantic sections, allowlist versions,
  presentation locale, operation expiry, and applicable experiment assignment. Document
  expiry and operation expiry MUST remain separate values.
- **FR-SCR-002**: The backend MUST control section set, order, semantic component types,
  variants, data, eligibility, feature flags, experiment assignment, and simple actions.
- **FR-SCR-003**: The client MUST control complex-component layout, local state, input
  interaction, animation, accessibility behavior, native navigation, and device behavior.
- **FR-SCR-004**: Every component type, variant, and declarative action MUST belong to the
  document's versioned allowlists.
- **FR-SCR-005**: A document MUST NOT contain executable code, arbitrary scripts,
  platform-specific view classes, arbitrary URLs, unrestricted navigation, or unrestricted
  client commands.
- **FR-SCR-006**: `ClientCapabilities` MUST report platform, application version, supported
  schema versions, component types, variants, actions, and requested presentation locale.
- **FR-SCR-007**: The backend MUST select a mutually supported schema and required
  components from reported capabilities.
- **FR-SCR-008**: An unknown optional section MUST be skipped without breaking compatible
  sections.
- **FR-SCR-009**: An unsupported required section MUST use a declared compatible fallback.
  If none exists, the client MUST show a safe local fallback and emit a diagnostic event.
- **FR-SCR-010**: A breaking screen or API contract change MUST use a new major version,
  migration guidance, and consumer compatibility tests. The prior-major support duration
  is **180 days** per CL-002.
- **FR-SCR-011**: Web is the only UI implementation in this feature. Shared contracts MUST
  remain free of web, Android, and iOS view implementation types.

#### Experiment and Onboarding Events

- **FR-EXP-001**: Feature flag `language-profile-onboarding-enabled` and experiment
  assignment MUST be separate concepts.
- **FR-EXP-002**: Experiment `language-profile-onboarding-layout`, version `1`, MUST contain
  guided and compact variants with configured weights of 50 percent each.
- **FR-EXP-003**: Guided MUST select one role per explained and confirmed step. Compact
  MUST select all roles on one screen and show in-place validation.
- **FR-EXP-004**: Assignment MUST use `ProductUserId`, experiment ID, experiment version,
  and one versioned deterministic rule. It MUST remain sticky for version `1`.
- **FR-EXP-005**: Any user without confirmed adult experiment eligibility (ineligible,
  unknown, or unavailable) MUST receive guided onboarding outside the experiment when
  product access is allowed and required consent is satisfied. The user MUST receive
  no assignment or exposure. An unknown or unavailable adult decision MUST NOT block
  ordinary guided onboarding. (Known-child status is not used because the product is
  adult-only.)
- **FR-EXP-006**: Assignment, document receipt, and cache storage MUST NOT count as
  exposure.
- **FR-EXP-007**: Exposure MUST occur only when the assigned variant's required interactive
  content is visible, present in the accessibility tree, and operable.
- **FR-EXP-008**: Exposure submission MUST be idempotent by user, experiment ID, and
  experiment version. Rendering a different variant MUST produce no exposure.
- **FR-EXP-009**: This slice MUST emit typed `onboarding_started`,
  `experiment_variant_rendered`, `validation_error`, `onboarding_completed`,
  `onboarding_exited`, `safe_fallback_rendered`, and `synchronization_failed` events.
  `onboarding_started` MUST mean the first interactive content is operable.
  `experiment_variant_rendered` MUST mean FR-EXP-007 is satisfied. `validation_error`
  MUST mean validation prevents progress or save. `onboarding_completed` MUST mean an
  accepted first `LanguageSet`. `safe_fallback_rendered` MUST mean a local fallback is
  operable. `synchronization_failed` MUST mean a profile mutation reaches a typed
  non-success result.
  `onboarding_exited` MUST mean an explicit user exit after start and before completion.
  It MUST NOT directly count as experiment abandonment.
- **FR-EXP-010**: Every client event MUST include `eventId`, `eventType`, `schemaVersion`,
  `occurredAt`, onboarding session ID, platform, application version, document ID, and
  correlation ID. Applicable events MUST include experiment, assignment, and operation
  identifiers. `occurredAt` MUST contain the best available occurrence time. For
  `experiment_variant_rendered`, it MUST represent when the assigned interactive content
  actually rendered. The server MUST add `receivedAt`. Exposure ingestion MUST return
  `counted` with `canonicalExposureAt`, or `diagnostic_only` with a bounded validation
  reason. The exposure event MUST carry or reference server-anchored timing evidence
  without prescribing its format.
- **FR-EXP-011**: Exact event-ID retries MUST count once. Reuse with a different canonical
  payload MUST return `event_identifier_reused` and preserve the first result. Product
  counts MUST also be unique by session and type for start and `onboarding_exited`, by
  accepted first `LanguageSet` for completion, by session and document for fallback, and
  by operation and result for synchronization failure. A derived abandonment MUST be
  unique by counted exposure. `onboarding_exited` MUST NOT increment abandonment.
  Validation attempts remain distinct.
- **FR-EXP-012**: Automated assignment and A/A fixtures MUST verify stable assignment,
  configured balance, event deduplication, assignment-exposure separation, and no
  systematic instrumentation difference between variants or equivalent online and
  offline timing paths. A production A/A volume gate MUST NOT block the first release.
- **FR-EXP-013**: Production experiment activation MUST require passing contract,
  security, accessibility, localization, and instrumentation tests. It MUST also require
  approved CL-003 and CL-004 decisions and reliable adult experiment eligibility for
  assignment candidates. If adult experiment eligibility becomes unavailable, new
  assignments MUST stop and guided onboarding MUST remain available for users who pass
  product-access and required-consent checks.
- **FR-EXP-014**: Any confirmed privacy, consent, security, child-safety, payment, or
  accessibility regression MUST stop new experimental delivery. Normal analysis MAY end
  as inconclusive. Its decision rule is governed by CL-003.
- **FR-EXP-015**: After experiment delivery stops, new onboarding MUST use guided behavior
  unless an approved ordinary product configuration selects another variant.
- **FR-EXP-016**: For an online exposure, `canonicalExposureAt` MAY equal `receivedAt`.
  For an offline exposure, the backend MUST derive `canonicalExposureAt` from verifiable
  server-anchored timing evidence. Client wall-clock time MUST NOT be the only evidence.
  The anchoring and verification mechanism is deferred to technical planning. An
  unverifiable or out-of-range offline exposure MUST remain available for operational
  diagnostics. It MUST NOT be a counted exposure or enter experiment outcome
  calculations.
- **FR-EXP-017**: Experiment abandonment MUST be derived after the approved outcome window
  (**24 hours** per CL-003). It applies only when a counted exposure has no associated
  accepted first `LanguageSet` inside the window starting at `canonicalExposureAt`. An
  explicit exit MAY provide an abandonment reason. It MUST NOT create another abandonment
  count. An associated completion inside the window MUST prevent abandonment.

#### Minimal Offline Behavior

- **FR-OFF-001**: A compatible cached `ScreenDocument` and catalogue MAY support one
  onboarding completion during temporary disconnection.
- **FR-OFF-002**: Each logical profile mutation MUST use one stable client-generated
  `OperationId` and one server-verifiable operation expiry governed by CL-002 (**7 days**).
  Before that expiry, the first valid use MAY create or change a `LanguageSet`. An exact
  retry before that expiry MUST return the same logical result.
- **FR-OFF-003**: Before operation expiry, reuse with a different canonical payload MUST
  return `operation_identifier_reused` and change no profile state. At or after expiry,
  every use MUST return `operation_expired`. It MUST NOT create, change, or replay a
  `LanguageSet` result.
- **FR-OFF-004**: A pending mutation MUST be bound to the `ProductUser` that created it.
  Another account MUST NOT view it, submit it, or receive its stored result. The public
  client partition key is a server-generated stable UUIDv4 `AccountBindingId` owned by
  `language_profile`, independent of `ProductUserId`, and never derived from it. A
  `ProductUser` MAY have no `AccountBindingId` before a language-profile head is
  initialized. Each language-profile head MUST have exactly one `AccountBindingId`.
  After the first successful profile-operation authorization creates the head, that
  binding MUST remain stable for the `ProductUser` while the head exists. Binding MUST
  NOT be pre-created in `identity_access`. The client MAY store only a schema-valid
  server-issued binding and MUST treat it as an opaque offline partition alias, not as
  authorization authority. Server authorization MUST always use the authenticated
  `ProductUserId` after JWT verification and identity resolution. On a newly resolved
  binding that differs from the open partition, or when the authenticated principal is
  uncertain, the client MUST immediately close and hide the prior IndexedDB partition
  and MUST NOT submit a pending mutation until online re-resolution.
- **FR-OFF-005**: A stale observed `LanguageSet` version MUST return
  `language_set_version_conflict`. The system MUST NOT silently merge or use last-write-wins.
- **FR-OFF-006**: An expired identity token MUST pause synchronization. Retry MAY resume
  only when valid authentication resolves the original `ProductUser`.
- **FR-OFF-007**: Expired or incompatible screen data MUST NOT start a new mutation. The
  `ScreenDocument` cache lifetime (**24 hours**) and the operation validity and replay
  lifetime (**7 days**) are separate CL-002 decisions.
- **FR-OFF-008**: Server commit order MUST decide concurrent changes. Server-issued time
  MUST decide screen and operation expiry. Client wall time MUST NOT extend validity or
  order commits.
- **FR-OFF-009**: This slice MUST support only one pending profile mutation per active
  onboarding session. After reconnection, the client SHOULD attempt the related exposure
  before the mutation. Exposure ingestion and profile mutation MUST remain independently
  idempotent. Analytics delay or failure MUST NOT block or roll back a valid mutation. A
  valid mutation MAY complete while exposure submission is delayed or fails. Generalized
  queues, cross-feature ordering, and automatic conflict merging are outside this slice.
- **FR-OFF-010**: A delayed exposure MUST remain queued for the approved bounded retry
  policy (**10 attempts within 7 days** per CL-002). Exposure and mutation contracts MUST
  carry shared correlation fields that permit late server-validated association. An
  outcome without an associated counted exposure MUST be excluded from experiment
  calculations. Generalized analytics delivery is outside this feature.
- **FR-OFF-011**: The system MUST retain sufficient state or validate sufficient
  server-issued evidence to prevent an expired `OperationId` from later being accepted as
  a new operation. The persistence, signing, and verification mechanism is deferred to
  technical planning.

**Public Mutation Outcome Precedence**: Authentication and account ownership are checked
first. At or after operation expiry, every use returns `operation_expired`. It is not
applied or replayed. Before expiry, a known exact payload returns its original logical
result. A known changed payload returns `operation_identifier_reused`. A first valid use
proceeds to validation and stale-base version checks. Canonical payload comparison uses
the server-owned operation record's stored `AccountBindingId` raw UUID bytes together
with the normalized language choices; the client MUST NOT supply the binding as mutation
authority. This rule defines public outcomes. It does not prescribe service or storage
structure.

#### Security, Accessibility, Observability, and Cost

- **FR-SEC-001**: Token validation, identity mapping, profile access, screen delivery, and
  event ingestion MUST follow least privilege.
- **FR-SEC-002**: JWTs MUST be at most 16 KiB. Profile mutation bodies MUST be at most 64
  KiB. `ScreenDocument` values MUST be at most 256 KiB. Event envelopes MUST be at most 16
  KiB. Strings and collections MUST have schema-defined bounds.
- **FR-SEC-003**: Authenticated and pre-authentication traffic MUST be rate-limited. Exact
  limits per CL-002: **60 reads, 10 mutations, 60 event submissions** per user per minute;
  pre‑authentication **120 requests per abuse‑control scope** per minute.
  Pre-authentication abuse control MUST NOT persist raw network addresses. Its mechanism
  is deferred.
- **FR-SEC-004**: Audit signals MUST cover mapping creation, mapping conflict, denied
  ownership, profile change, operation-ID conflict, unsafe screen fallback, and experiment
  safety stop.
- **FR-SEC-005**: Logs, traces, events, and errors MUST exclude bearer tokens, raw external
  subjects, trust material, and selected language values.
- **FR-SEC-006**: This feature's personal-data inventory MUST include identity-mapping
  metadata, `LanguageSet` history, idempotency records, assignments, exposures, onboarding
  events, and audit records. An owner export contribution MUST include the records for that
  owner, except authentication secrets and trust material. It MUST include no other user's
  data.
- **FR-SEC-007**: A valid deletion instruction from a future platform boundary MUST make
  every personal-data category in FR-SEC-006 inaccessible and delete or irreversibly
  de-identify it within the approved CL-001 deadlines (**30 days active, 90 days backup**).
  Orchestration is outside this feature.
- **FR-SEC-008**: The product is adult-only. Known-child status is not evaluated. All users
  are treated as adults for onboarding. Experiment eligibility still requires confirmed
  adult age via IdP claims or internal age data per CL-004. Missing or unknown adult
  eligibility disables assignment and returns guided onboarding.
- **FR-SEC-009**: This feature MUST collect no voice, AI prompt, password, parent link,
  teacher link, payment, or billing data.
- **FR-A11Y-001**: Guided, compact, and safe fallback web flows MUST meet WCAG 2.2 AA.
- **FR-A11Y-002**: Every selection, confirmation, correction, and submission action MUST
  work by keyboard without a keyboard trap.
- **FR-A11Y-003**: Focus MUST remain visible. A step change MUST focus its heading. A failed
  submit MUST focus an error summary linked to invalid controls.
- **FR-A11Y-004**: Every control MUST expose accessible name, role, state, required state,
  selected value, and error association.
- **FR-A11Y-005**: Validation errors MUST use text, identify the language role, be
  programmatically associated, and not rely on color alone.
- **FR-A11Y-006**: Language choices MUST display a localized name and an autonym when both
  exist and differ.
- **FR-A11Y-007**: User-visible contract text MUST use Unicode NFC. Opaque identifiers MUST
  NOT be normalized.
- **FR-A11Y-008**: Right-to-left layout MUST preserve logical reading, selection, and focus
  order. Script and regional distinctions MUST remain explicit.
- **FR-A11Y-009**: The document MUST declare its presentation locale and direction. Before
  the first save, the backend MUST resolve the requested client locale to an available
  locale or a declared fallback. Later documents MUST use the accepted learning language.
- **FR-A11Y-010**: Target counts and guided-step counts MUST use the presentation locale's
  plural rules and number formatting.
- **FR-A11Y-011**: Browser acceptance MUST cover the approved support window: **latest two
  stable major releases of Chrome, Edge, Firefox, and Safari** per CL-002.
- **FR-OBS-001**: Feature operations MUST emit structured logs, bounded-cardinality metrics,
  and distributed traces with correlation identifiers.
- **FR-OBS-002**: Signals MUST cover authentication failures, mapping outcomes, ownership
  denial, bounded product-access and consent outcomes, guided experiment-eligibility
  fallback, request latency, request error rates, document fallback, assignment, exposure,
  exposure timing validation, counted and diagnostic-only exposure, delayed or failed
  exposure ingestion, explicit onboarding exit, completion association, derived
  abandonment, validation, mutation retry, version conflict, and synchronization failure.
- **FR-OBS-003**: User, subject, event, operation, session, assignment, and trace identifiers
  MUST NOT be metric labels. They MAY appear in access-controlled logs or traces.
- **FR-OBS-004**: Operations MUST alert on every identity-mapping conflict. Thresholds for
  synchronization failure, fallback, and error alerts: **5 consecutive sync failures** or
  **>5% errors/fallbacks across 20 attempts in 24 hours** per CL-002.
- **FR-COST-001**: This feature MUST invoke no AI generation, image generation, TTS, speech
  recognition, pronunciation assessment, or paid per-request AI or media operation.
- **FR-COST-002**: Infrastructure cost MUST be measured for approximately 1,000 first-year
  users. Public rollout MUST use the approved budget of **≤ 100 USD per month** per CL-002.

### Key Entities

- **ProductUser**: Internal identity resolved from an external mapping.
- **ExternalIdentityMapping**: Unique issuer-subject mapping to one internal user.
- **LanguageOption**: Versioned catalogue identity with language, script, region,
  direction, role support, and current support status.
- **LanguageSet**: Versioned owner choices and active status.
- **ClientCapabilities**: Versioned client support declaration.
- **ScreenDocument**: Semantic onboarding document with expiry and fallbacks.
- **ProfileMutation**: Account-bound idempotent mutation with observed version.
- **ExperimentAssignment**: Sticky versioned assignment for one internal user.
- **OnboardingEvent**: Typed client event used only by this onboarding slice.
- **CountedExposure**: Validated exposure with a `canonicalExposureAt` that is eligible for
  experiment analysis.

### Requirement Traceability

| Requirement Group | Acceptance Criteria | Primary Failure Modes | Primary Risks |
|-------------------|---------------------|-----------------------|---------------|
| `FR-AUTH-*` | AC-US1-001, AC-US1-002, AC-US1-004, AC-US1-005 | FM-AUTH-001 through FM-AUTH-008, FM-OWN-001, FM-DEPENDENCY-001, FM-EXP-006 | RISK-001, RISK-002, RISK-003, RISK-019, RISK-020 |
| `FR-LS-*` | AC-US1-003, AC-US2-001 through AC-US2-004 | FM-LS-001 through FM-LS-004 | RISK-004 |
| `FR-SCR-*` | AC-US3-001 | FM-SCR-001 through FM-SCR-003 | RISK-006 |
| `FR-EXP-*` | AC-US3-002 through AC-US3-007 | FM-EXP-001 through FM-EXP-006 | RISK-007, RISK-008, RISK-009, RISK-016, RISK-018, RISK-020 |
| `FR-OFF-*` | AC-US4-001 through AC-US4-005 | FM-OFF-001 through FM-OFF-006 | RISK-010, RISK-011, RISK-017 |
| `FR-SEC-*`, `FR-OBS-*`, `FR-COST-*` | AC-US1-004, AC-US1-005, AC-US4-005, SC-007, SC-008, SC-012 | FM-SEC-001, FM-SEC-002, FM-DEPENDENCY-001, FM-EXP-006, FM-OFF-006 | RISK-012, RISK-013, RISK-014, RISK-017, RISK-019, RISK-020 |
| `FR-A11Y-*` | AC-US5-001 through AC-US5-004 | FM-SCR-002 | RISK-015 |

## Domain Model Impact *(mandatory)*

**Affected Concepts**: `ProductUser`, `ExternalIdentityMapping`, `LanguageOption`,
`LanguageSet`, and the future association from `LearningUnit` to `LanguageSet` version.

**Invariants**:

- **DM-001**: One `ExternalIdentity` MUST map to at most one `ProductUser`.
- **DM-002**: External issuer and subject MUST NOT be the canonical product user ID.
- **DM-003**: One `ProductUser` MUST have at most one active `LanguageSet`.
- **DM-004**: `LanguageSet` versions MUST start at `1` and increase by one for each accepted
  changed save.
- **DM-005**: Each version MUST contain one native option, one learning option, and a
  unique target set within the approved limit of **5** targets (CL-001).
- **DM-006**: Native MUST NOT occur in the target set. Learning MAY occur in the target
  set. Native and learning MAY be equal.
- **DM-007**: Stored role selections and version metadata MUST be immutable. Active status
  MAY transition once from active to inactive.
- **DM-008**: A current catalogue support annotation MUST NOT rewrite stored version data.
- **DM-009**: Before operation expiry (**7 days**), one user, `OperationId`, and canonical
  payload MUST produce one logical mutation result. The canonical payload includes the
  server-resolved `AccountBindingId` captured at operation authorization and MUST NOT
  include `ProductUserId` or a client-supplied binding. At or after expiry, the identifier
  MUST produce only `operation_expired`. It MUST NOT later be accepted as a new operation.
- **DM-010**: One user and experiment version MUST have at most one assignment and one
  counted exposure.
- **DM-011**: A future `LearningUnit` MUST retain its creation-time `LanguageSet` version
  until a separate explicit migration changes that association.
- **DM-012**: One counted exposure MUST produce at most one experiment outcome for the
  approved window (**24 hours**). Completion and abandonment MUST be mutually exclusive.
  `onboarding_exited` MUST NOT be an independent experiment outcome.

**Learning Subject Impact**: N/A. This feature creates no word, expression, or grammar
pattern.

**LearningUnit Readiness**: N/A. This feature creates no `LearningUnit` and requires no
`LearningUnit` persistence model or fixture.

## Failure Modes *(mandatory)*

| ID | Trigger | Required Behavior | Data Integrity | Retry or Fallback | User-Visible Result |
|----|---------|-------------------|----------------|-------------------|---------------------|
| FM-AUTH-001 | Token is missing | Reject before mapping | No read or write | Authenticate and retry | `authentication_required` |
| FM-AUTH-002 | Token is expired | Reject using server time | Pending mutation remains local | Obtain a valid token | `token_expired` |
| FM-AUTH-003 | Token is invalid | Reject with bounded reason | No read or write | Replace token | `invalid_token` |
| FM-AUTH-004 | Product access is denied | Reject before onboarding | No new user or mapping; no profile change or assignment | Resolve outside this feature | `identity_not_mappable` |
| FM-AUTH-005 | Required product-use consent is unsatisfied | Reject before onboarding | No new user or mapping; no profile change or assignment | Satisfy consent outside this feature | `consent_required` |
| FM-AUTH-006 | User is disabled | Deny profile access | Existing data is not exposed | Resolve lifecycle outside this feature | `account_disabled` |
| FM-AUTH-007 | User is deleted | Deny profile access and old-data rebinding | Deleted data is not restored | Resolve lifecycle outside this feature | `account_deleted` |
| FM-AUTH-008 | Identity mappings conflict | Deny and audit | Mappings remain unchanged | Operator resolution outside this feature | `account_access_unavailable` |
| FM-OWN-001 | Caller attempts another owner's operation | Return non-enumerating denial | Both profiles remain unchanged | None | `resource_not_found` |
| FM-LS-001 | Target set is empty, duplicated, or over limit (5) | Reject validation | Active version unchanged | Correct the choices | Empty: `target_language_required`; duplicate: `duplicate_target_language`; over limit: `target_language_limit_exceeded` |
| FM-LS-002 | Native is also a target | Reject validation | Active version unchanged | Correct the roles | `native_language_is_target` |
| FM-LS-003 | Option or required script is unsupported | Reject validation | Active version unchanged | Refresh catalogue and choose again | Unsupported: `unsupported_language`; ambiguous script: `writing_system_required` |
| FM-LS-004 | Observed version is stale | Reject the mutation | No merge or lost update | Refresh current profile | `language_set_version_conflict` |
| FM-SCR-001 | Optional section is unknown | Skip it | Profile unchanged | Continue rendering | Remaining screen works |
| FM-SCR-002 | Required section is unsupported | Use declared fallback | Profile unchanged until submit | Safe local fallback if none | Usable fallback |
| FM-SCR-003 | Document contains a forbidden action or value | Do not execute it | Profile unchanged | Safe local fallback | Fallback plus diagnostic |
| FM-EXP-001 | Assigned variant is not rendered | Record no exposure | Assignment remains | None | Onboarding MAY continue |
| FM-EXP-002 | An exposure event is retried | Return the original ingestion result and count at most once | Counted or diagnostic-only status remains unchanged | Retry the same event ID and payload | No duplicate effect |
| FM-EXP-003 | Protection regression is confirmed | Stop new experiment delivery | Accepted profile data remains | Guided onboarding | Guided variant |
| FM-EXP-004 | Offline exposure timing is unverifiable or outside the accepted range | Retain it as diagnostic-only and exclude it from analysis | Assignment and profile remain unchanged | Exact delivery retries preserve the diagnostic-only result | Onboarding remains usable |
| FM-EXP-005 | An exit is retried, or completion is associated after an earlier exit | Deduplicate the exit and derive one final outcome after the outcome window | No duplicate abandonment; accepted profile remains | Associate delayed records through correlation fields | No duplicate user-visible effect |
| FM-EXP-006 | Product access is allowed and required consent is satisfied, but adult experiment eligibility is not confirmed | Return guided onboarding outside the experiment | No assignment or exposure; the user and profile flow remain available | Re-evaluate on a later onboarding request | Guided onboarding |
| FM-OFF-001 | Commit succeeds but response is lost | Replay exact operation result before operation expiry | At most one version is created | Retry the same ID and payload before operation expiry | Save appears once |
| FM-OFF-002 | Before operation expiry, an Operation ID is reused with a changed canonical payload | Reject reuse | Profile unchanged | Use a new ID after correction | `operation_identifier_reused` |
| FM-OFF-003 | Another account opens the client or a different `AccountBindingId` is resolved | Hide and block pending operation; close the prior IndexedDB partition | Neither account changes | Return to original account and re-resolve online | No cross-account data |
| FM-OFF-004 | Screen cache is expired or incompatible | Do not start a mutation | Existing profile unchanged | Reconnect and fetch a document | Safe reconnect screen |
| FM-OFF-005 | Operation expiry has passed | Reject without create, change, or replay; prevent later acceptance as new | Profile and prior result remain unchanged | Fetch current profile before creating a new operation ID | `operation_expired` |
| FM-OFF-006 | Exposure ingestion is delayed or unavailable while a valid profile mutation synchronizes | Complete the mutation independently and keep the exposure queued under the approved bound (10 attempts/7 days) | Do not roll back the accepted profile; exclude an unassociated outcome | Retry exposure and associate it later through correlation fields | The valid save succeeds |
| FM-SEC-001 | Input limit is exceeded | Reject before logical mutation | Profile unchanged | Correct the input | `input_limit_exceeded` |
| FM-SEC-002 | Rate limit is exceeded | Reject before logical mutation | Profile unchanged | Retry after returned interval | `rate_limit_exceeded` |
| FM-DEPENDENCY-001 | Product-access or required-consent evaluation is unknown, unavailable, or returns no valid decision | Fail closed before onboarding | No new user or mapping; no profile access or change; no assignment | Retry after the decision becomes reliable | `eligibility_unavailable` with the affected decision kind |

## Contract and Compatibility Impact *(mandatory)*

**External Consumers**: The web client consumes authenticated profile operations,
capability declarations, semantic screens, experiment assignments, onboarding events,
offline mutation envelopes, synchronization results, and typed errors. Future Android and
iOS clients are compatibility consumers only.

**Canonical Contract Sources**: Logical TypeSpec source set
`AuthenticatedLanguageProfileOnboardingContracts` is canonical for every listed external
wire surface that TypeSpec can express. Its physical path and package layout are deferred
to planning. TypeSpec definitions MUST exist before implementation. If TypeSpec cannot
express a required surface, planning MUST stop until a constitution-required ADR names
another canonical format. No TypeSpec file or ADR is created by this specification.

**Required Contract Surfaces**:

- authenticated profile read and mutation;
- client-visible product-access, required-consent, and guided experiment-fallback outcomes;
- client capability declaration;
- `ScreenDocument`, semantic sections, fallbacks, and declarative actions;
- experiment assignment and exposure submission;
- onboarding event envelope;
- offline mutation envelope and synchronization result; and
- typed authentication, authorization, validation, compatibility, and conflict errors.

The `Eligibility and Consent Boundary` MUST remain a provider-neutral application
boundary. If planning places that boundary across a process, service, or externally
consumed wire interface, TypeSpec MUST be its canonical wire source when TypeSpec can
express it. If the boundary remains an internal modular-monolith interface, it MUST be a
documented internal application contract. It MUST NOT enter the external TypeSpec source
set. Client-visible eligibility outcomes, guided-fallback behavior, and typed API errors
MUST remain canonical TypeSpec surfaces in either placement.

The exposure and event contracts MUST distinguish client-provided `occurredAt`,
server-added `receivedAt`, and server-validated `canonicalExposureAt`. An ingestion result
MUST distinguish `counted` from `diagnostic_only`. A diagnostic-only result MUST use a
bounded reason. `canonicalExposureAt` MUST be present only for a counted exposure. The
contracts MUST represent `onboarding_exited` as an event and abandonment as a derived
outcome. Exposure and mutation envelopes MUST carry shared correlation fields for late
association. The offline mutation contract MUST expose exactly one operation expiry (**7 days**).
The exposure contract MUST carry or reference sufficient server-anchored timing evidence.
Its exact format is deferred to planning.

Export and deletion orchestration contracts are deferred. FR-SEC-006 and FR-SEC-007 define
only this feature's data contribution and deletion property.

**Schema and Consumer Versions**: Initial external contracts use major version `v1`.
`ScreenDocument` schema starts at `1`. The prior-major support window is **180 days** per CL-002.

**Breaking Change Policy**: FR-SCR-010 is canonical. A breaking change uses a new major
version, migration guidance, and consumer compatibility tests.

**Generated Artifacts**: OpenAPI, JSON Schema, SDK inputs, and documentation are derived.
They MUST NOT be edited manually. Planning selects and pins generators and configuration.
CI MUST regenerate them and fail on an unexplained repository diff. Output MUST remain
stable for unchanged canonical inputs, tool versions, and configuration.

**TypeSpec Boundary**: TypeSpec MUST NOT define database schemas, internal domain entities,
eligibility implementation, storage implementation, or UI implementation details. An
internal modular-monolith eligibility interface MUST remain outside the external TypeSpec
source set. A cross-process or externally consumed eligibility wire interface MUST use
TypeSpec where TypeSpec can adequately express it.

**Backend Ownership**: FR-SCR-002 defines backend-owned screen behavior.

**Client Ownership**: FR-SCR-003 defines client-owned behavior.

**Screen Contract Restrictions**: FR-SCR-004 and FR-SCR-005 define allowlists and forbidden
content.

**Client Capabilities and Fallbacks**: FR-SCR-006 through FR-SCR-009 define negotiation,
optional-section behavior, and required fallbacks.

**Older and Newer Clients**: Both use the highest mutually supported schema. A client with
no mutual schema uses the safe local fallback. Support duration is **180 days** per CL-002.

## Offline Behavior *(mandatory)*

**Available Offline**: FR-OFF-001 permits one onboarding completion from compatible,
unexpired cached data. New document retrieval, eligibility decisions, and generalized
offline workflows remain unavailable.

**Operation Identity and Idempotency**: FR-OFF-002, FR-OFF-003, FR-OFF-011, and Public
Mutation Outcome Precedence define one operation lifetime (**7 days**), exact retry,
changed-payload, expiry, and expired-identifier non-reuse behavior.

**Synchronization and Conflicts**: FR-OFF-004 through FR-OFF-006 define account binding,
stale-version conflict, and expired-token pause. FR-OFF-009 and FR-OFF-010 define the one
pending mutation, non-blocking exposure delivery, bounded retry (**10 attempts/7 days**),
and late association. Multiple pending-operation ordering, automatic merging, generalized
analytics delivery, background job infrastructure, and cross-feature queues are deferred.

**Cache and Expiration**: FR-OFF-007 governs stale data. Screen cache lifetime (**24 hours**)
and the one operation validity and replay lifetime (**7 days**) remain separate CL-002 decisions.
A connected client honors a stopped experiment immediately. A disconnected client MAY use
only the original unexpired document.

**Time Source**: Server time remains authoritative for screen validity, mutation validity,
commit order, and operation expiry. Exposure timing follows FR-EXP-010 and FR-EXP-016.
Client wall-clock time MAY contribute to `occurredAt`. It MUST NOT establish an offline
`canonicalExposureAt` by itself.

## Security, Privacy, and Child Safety *(mandatory)*

**Authentication and Authorization**: FR-AUTH-001 through FR-AUTH-011 define JWT trust,
identity mapping, eligibility, provider neutrality, and owner-only access.

**Ownership and Input Validation**: FR-AUTH-010, FR-OFF-004, and FR-SEC-002 are canonical.
External fields use typed schemas with bounded strings and collections. Public wire
models expose `AccountBindingId` rather than `ProductUserId`. Mutation requests MUST NOT
accept a client-supplied account binding as authorization input.

**Abuse Controls**: FR-SEC-003 and FR-SEC-004 require rate limits and slice-specific audit
signals. Exact limit values per CL-002: **60 reads, 10 mutations, 60 events** per user/min;
pre‑auth **120/min**. No IP digest, prefix size, rotation algorithm, or rate-limiter storage
model is selected here.

**Data Rights**: This feature contributes the data listed in FR-SEC-006. FR-SEC-007 defines
its deletion property (**30 days active, 90 days backup**). No existing data-rights service
is assumed. Request intake, orchestration, legal policy, and implementation are deferred.
Durations per CL-001.

**Retention and Redaction**: FR-SEC-005 defines redaction. `AccountBindingId` is
pseudonymous personal data: it MUST NOT appear as a metric label, span attribute,
ordinary log field, error context, or audit detail, and participates in owner-scoped
`language_profile` export and deletion. CL-001 contains every approved retention and
deletion period. All periods are centrally configurable.

**Child, Parent, and Teacher Access**: The product is adult-only. Known-child status is not
evaluated. Parent and teacher relationships are outside this feature. CL-004 selects the
initial decision source. Public onboarding requires reliable product-access and
required-consent decisions under FR-AUTH-007. Adult experiment eligibility gates experiment
activation under FR-EXP-013. It does not gate ordinary guided onboarding.

**Separate Child Threat Analysis**: Not applicable — product is adult-only.

**Separate Child Privacy Analysis**: Not applicable — product is adult-only.

**Voice and Generated Content**: N/A. This feature records no voice and generates no
content.

**AI Prompt Data**: N/A. This feature sends no data to an AI system.

## Observability Requirements *(mandatory)*

**Structured Logs**: FR-OBS-001 through FR-OBS-003 define slice-specific structured logs,
redaction, and correlation. Retention per CL-001 (**60 days logs, 14 days traces**).

**Metrics**: Required bounded signals appear in FR-OBS-002. Allowed labels are operation
class, bounded result code, platform, schema version, experiment version, variant, and
fallback, timing-validation, and event-delivery reason. Event timestamps and identifiers
MUST remain in controlled logs or traces. They MUST NOT become metric labels.

**Distributed Traces**: Traces cover token validation, identity resolution, screen
delivery, profile mutation, synchronization, exposure ingestion, timing validation, event
ingestion, and late exposure-to-mutation association. One correlation identifier
propagates across these boundaries.

**Alert Conditions**: FR-OBS-004 defines the feature alerts: **5 consecutive sync failures**
or **>5% errors/fallbacks across 20 attempts in 24 hours**. These alerts do not create a
general observability platform.

**Required Outcomes**: Assignment and exposure remain separate. Counted and
diagnostic-only exposures remain distinguishable. Explicit exit and derived abandonment
remain distinguishable. Exact retries do not change product counts. Delayed or failed
analytics delivery does not change a valid profile result. Fail-closed product-access and
consent outcomes remain distinct from guided experiment-eligibility fallback.
Authentication, fallback, conflict, and synchronization outcomes remain observable.
Background jobs, AI or media usage, generated-content rejection, and learning-review
outcomes are N/A because this slice has none.

## AI and Infrastructure Cost Impact *(mandatory)*

**AI Capabilities**: N/A. FR-COST-001 forbids AI and paid media operations in this slice.

**AI Stages and Schemas**: N/A. No generation, validation, or judging stage exists.

**Canonical Data Boundary**: N/A. No AI output exists.

**Pre-Judge Checks**: N/A. No AI judge exists.

**Evaluation Gate**: N/A. No AI acceptance decision exists.

**Operation Records**: N/A. No AI operation record exists.

**Provider Replacement**: N/A. No AI provider is used.

**Paid-Operation Attribution**: N/A. This slice has no paid per-request AI or media
operation.

**Cost Budget**: Infrastructure cost is measured at approximately 1,000 first-year users.
The budget is **≤ 100 USD per month** per CL-002.

**Delivery Impact**: This greenfield feature requires the first backend and web runtime
capabilities. Process structure, Dockerfiles, Docker Compose, and deployment topology are
deferred to technical planning. Container-first constitution requirements still apply.
No delivery configuration is created by this revision.

## Experiment Impact *(mandatory)*

**Feature Flag**: `language-profile-onboarding-enabled` controls delivery. It is separate
from experiment assignment.

**Experiment Identifier and Version**: `language-profile-onboarding-layout`, version `1`.

**Hypothesis**: Compact onboarding increases the primary completion metric compared with
guided onboarding.

**Primary Metric**: Unique eligible users with a counted exposure who create an associated
first `LanguageSet` inside the approved outcome window (**24 hours** per CL-003) starting at
`canonicalExposureAt`, divided by unique eligible users with a counted exposure in that
variant. Outcomes without an associated counted exposure MUST be excluded.

**Guardrail Metrics**:

- synchronization-failure rate among users with a counted exposure (threshold **≤ 2%**);
- safe-fallback rate among assigned render attempts (threshold **≤ 1%**);
- sessions with repeated validation errors;
- diagnostic-only exposure rate among submitted exposures;
- accepted first `LanguageSet` records not associated with a counted exposure;
- derived abandonment rate, defined as counted exposures without an associated accepted
  first `LanguageSet` inside the approved outcome window divided by counted exposures; and
- confirmed privacy, consent, security, child-safety, payment, or accessibility regressions (threshold **zero**).

An explicit exit MAY provide a bounded abandonment reason. It MUST NOT add another
abandonment count.

Numeric guardrail thresholds and the normal review window are per CL-003. Confirmed
protection regressions have a required threshold of zero under FR-EXP-014.

**Target Population**: Authenticated, enabled web users without an active `LanguageSet`.
They MUST have allowed product access and satisfied required product-use consent.
Adult experiment eligibility MUST be confirmed. Their clients MUST support both variants.

**Exclusion Rules**: Denied, unknown, or unavailable product access and unsatisfied,
unknown, or unavailable required consent block onboarding before assignment. Disabled or
deleted users and mapping conflicts also block onboarding. Users without confirmed adult
experiment eligibility are excluded from assignment only. They MUST receive guided
onboarding when product access is allowed and required consent is satisfied. Existing
profiles, incompatible clients, internal test identities, and automation are also excluded
from assignment. A safe-fallback attempt remains in guardrail counts but creates no exposure.

**Variants and Weights**: Guided is variant A at 50 percent. Compact is variant B at 50
percent.

**Assignment Unit**: Internal `ProductUserId`.

**Assignment and Exposure**: FR-EXP-004 and FR-EXP-006 through FR-EXP-008 are canonical for
assignment and rendering. FR-EXP-010 and FR-EXP-016 are canonical for exposure timing and
analysis eligibility.

**Start Conditions**: Automated deterministic and A/A fixtures pass. Both variants pass
contract, security, accessibility, localization, and fallback tests. CL-003 and CL-004 are
approved. Reliable adult experiment-eligibility decisions are available for assignment
candidates. The separate feature flag is enabled. Public guided onboarding has the
separate product-access and required-consent prerequisites in FR-AUTH-007.

**Stop Conditions**: FR-EXP-014 stops on a protection regression. Normal review, minimum
sample (**≥100 per variant**), analysis, guardrail thresholds, and winner rules per CL-003.
The experiment MAY finish as inconclusive. No production A/A volume gate blocks launch.

**Behavior After End**: FR-EXP-015 keeps guided as ordinary default unless a reviewed
product decision changes configuration. An ended assignment no longer controls new
screens.

**Projected Scale**: Approximately 1,000 users in the first year. The experiment MUST NOT
promise statistical significance at this scale.

**Child Safety Review**: Product is adult-only. No child-specific exclusions apply beyond
the general adult age verification required for experiment eligibility.

## Accessibility and Localization *(mandatory)*

**Affected Platforms**: Web UI and shared contracts are affected. Android and iOS UI are
out of scope. Future native clients remain contract compatibility consumers.

**Accessibility**: FR-A11Y-001 through FR-A11Y-005 define keyboard, focus, screen-reader,
and error behavior for guided, compact, and safe fallback.

**Language and Locale**: FR-A11Y-006 through FR-A11Y-010 define language names, Unicode
normalization, writing systems, regions, direction, and presentation locale. The flow
shows no pronunciation, date, currency, or payment value. Those formatting rules are N/A.

**Browser Support**: The measurable browser window is **latest two stable major releases
of Chrome, Edge, Firefox, and Safari** per CL-002.

**Native Behavior**: Shared contracts contain no web, Android, or iOS view class,
navigation implementation, or accessibility implementation detail.

**Acceptance and Test Links**: AC-US5-001 through AC-US5-004 map to the accessibility and
localization test rows below.

## Risks

| ID | Risk | Required Control | Required Evidence |
|----|------|------------------|-------------------|
| RISK-001 | JWT trust is misconfigured | FR-AUTH-001 through FR-AUTH-003 | Authentication matrix |
| RISK-002 | External identity becomes the product identifier | FR-AUTH-004 | Identity fixtures |
| RISK-003 | A caller reads another user's profile | FR-AUTH-010 | Two-user authorization matrix |
| RISK-004 | Invalid role combinations corrupt a profile | DM-003 through DM-008 | Domain invariant tests |
| RISK-006 | A screen is incompatible or invokes unsafe behavior | FR-SCR-004 through FR-SCR-009 | Schema and capability fixtures |
| RISK-007 | Assignment is counted as exposure | FR-EXP-006 through FR-EXP-008 | Instrumentation fixtures |
| RISK-008 | Low traffic produces a false experiment conclusion | CL-003 and inconclusive outcome | Analysis test dataset |
| RISK-009 | A user without confirmed adult eligibility enters experiment version 1 | FR-EXP-005 | Adult-eligibility fixtures |
| RISK-010 | Lost responses or expired-ID reuse create duplicate versions | FR-OFF-002, FR-OFF-003, and FR-OFF-011 | Concurrent retry and expired-ID resurrection tests |
| RISK-011 | Account switching exposes a pending mutation | FR-OFF-004 | Account-switch tests |
| RISK-012 | Undefined retention or deletion policy creates legal risk | CL-001 | Approved policy and boundary tests |
| RISK-013 | Abuse or failures are not observable | FR-SEC-003, FR-OBS-001 through FR-OBS-004 | Rate and fault tests |
| RISK-014 | Greenfield runtime cost exceeds expectations | CL-002 and FR-COST-002 | Cost report at projected scale |
| RISK-015 | Accessibility or language identity prevents completion | FR-A11Y-001 through FR-A11Y-011 | Accessibility and localization matrices |
| RISK-016 | Receipt time or client wall-clock time biases offline exposure windows | FR-EXP-010 and FR-EXP-016 | Online, anchored offline, skewed, unverifiable, and out-of-range timing fixtures |
| RISK-017 | Analytics failure blocks a valid save or prevents unbiased late association | FR-OFF-009 and FR-OFF-010 | Event-delivery fault and late-association tests |
| RISK-018 | Explicit exits and derived abandonments are counted twice | DM-012, FR-EXP-009, FR-EXP-011, and FR-EXP-017 | Exit retry, exit-plus-completion, and outcome-window fixtures |
| RISK-019 | Unknown or unavailable product-access or required-consent evaluation fails open | FR-AUTH-006 and FR-AUTH-007 | Fail-closed decision matrix |
| RISK-020 | Adult experiment-eligibility uncertainty blocks guided onboarding or creates an assignment | FR-AUTH-007, FR-EXP-005, and FR-EXP-013 | Guided-fallback and activation-gate fixtures |

## Test Strategy *(mandatory)*

| Risk or Requirement | Test Type | Fixture, Dataset, or Matrix | Required Evidence |
|---------------------|-----------|-----------------------------|-------------------|
| DM-003 through DM-009, FR-LS-001 through FR-LS-012, AC-US1-003, AC-US2-001 through AC-US2-004, FM-LS-001 through FM-LS-004, RISK-004 | Domain and storage integration tests | Valid, invalid, unchanged, versioned, catalogue-change, and two-client race operations | Every invariant and public result passes |
| FR-AUTH-001 through FR-AUTH-009, AC-US1-001, AC-US1-002, AC-US1-004, FM-AUTH-001 through FM-AUTH-008, FM-DEPENDENCY-001, RISK-001, RISK-002, RISK-019 | Authentication and fault-injection tests | JWT trust, concurrency, disabled, deleted, and mapping conflict; each allowed, denied, unknown, or unavailable product-access state with satisfied consent; each satisfied, unsatisfied, unknown, or unavailable consent state with allowed access | Exact typed result; fail closed for unsafe access or consent; one mapping only when both checks pass |
| FR-AUTH-010, FR-OFF-004, AC-US4-004, FM-OWN-001, FM-OFF-003, RISK-003, RISK-011 | Authorization tests | Two users across read, mutation, retry, and pending-operation flows; account-switch with distinct `AccountBindingId` partitions | Zero cross-user data or result disclosure; old partition closed on binding change |
| Required TypeSpec surfaces, FR-AUTH-006, FR-AUTH-007, FR-SCR-001, FR-SCR-010, FR-EXP-010, FR-EXP-016, FR-OFF-002, FR-OFF-003, FR-OFF-010, FR-OFF-011, FM-SCR-001 through FM-SCR-003 | Contract tests | Client-visible eligibility outcomes and errors, the selected internal or cross-process eligibility-boundary placement, valid and invalid v1 requests, event times, exposure results, operation expiry, and screens | Client-visible outcomes remain TypeSpec; a wire boundary uses TypeSpec, while an internal boundary uses a documented application contract outside the external TypeSpec source set |
| AC-US1-001 through AC-US1-005, AC-US3-001 through AC-US3-007, AC-US4-001 through AC-US4-005 | End-to-end onboarding tests | First allowed access through guided and compact, unknown-adult guided fallback, online and temporarily offline completion, exit, and analytics outage | One internal user and active profile when allowed; zero assignment for fallback users; correct experiment outcome and mutation result |
| FR-SCR-004 through FR-SCR-009, AC-US3-001, FM-SCR-001 through FM-SCR-003, RISK-006 | Schema and compatibility tests | Forbidden content, older, current, newer, and future-native capability fixtures | Highest mutual schema or exact safe fallback |
| FR-EXP-004, FR-EXP-012, FR-EXP-016, AC-US3-002, AC-US3-003, FM-EXP-001, RISK-007, RISK-016 | Property and automated A/A tests | Versioned deterministic users, configured weights, and equivalent variant, online, and offline event streams | Stable assignment, configured balance, no exposure before render, and no systematic instrumentation difference |
| DM-010, DM-012, FR-EXP-008 through FR-EXP-011, FR-EXP-017, AC-US3-004, AC-US3-007, FM-EXP-002, FM-EXP-005, RISK-018 | Event idempotency and outcome tests | Exact event retries, changed-payload reuse, exit-only, exit retry, exit then in-window completion, and completion outside the window | One event count or typed reuse rejection and one mutually exclusive outcome per counted exposure |
| FR-EXP-010, FR-EXP-016, AC-US3-006, FM-EXP-004, RISK-016 | Exposure timing tests | Online receipt, valid offline anchor, delayed ingestion, client clock skew, unverifiable evidence, and out-of-range evidence | Expected `canonicalExposureAt` or diagnostic-only result; no offline receipt-time substitution without valid anchoring |
| FR-EXP-005, FR-EXP-013, FR-SEC-008, AC-US1-005, AC-US3-005, FM-AUTH-004, FM-AUTH-005, FM-EXP-006, RISK-009, RISK-020 | Eligibility and child-safety tests | Confirmed, ineligible, unknown, and unavailable adult eligibility; satisfied consent | Only confirmed eligible adults receive assignments; every other allowed user receives guided onboarding with zero assignment and exposure |
| FR-AUTH-007, FR-EXP-013, CL-004, FM-DEPENDENCY-001, FM-EXP-006, RISK-019, RISK-020 | Rollout-gate and fault-injection tests | Reliable, unknown, and unavailable product access, required consent, and adult experiment eligibility with onboarding and experiment flags independently enabled | Public onboarding runs only with reliable access and consent; A/B runs only with reliable adult decision; adult-only failure returns guided onboarding |
| FR-OFF-001 through FR-OFF-011, AC-US2-003, AC-US4-001 through AC-US4-004, FM-LS-004, FM-OFF-001 through FM-OFF-005, RISK-010, RISK-011 | Offline and idempotency tests | Lost response, first and exact use before expiry, changed payload before expiry, every payload after expiry, expired-ID resurrection attempt, expired token, stale version, two-client race, account switch, and expired or incompatible screen | One result, explicit conflict, pause, isolation, terminal expiry, or fallback; an expired ID is never applied or replayed |
| FR-OFF-009, FR-OFF-010, AC-US4-005, FM-OFF-006, RISK-017 | Analytics-delivery fault tests | Healthy reconnect ordering, exposure endpoint unavailable, delayed success, retry exhaustion, mutation response loss, and late association | Healthy reconnect attempts exposure first; valid profile save succeeds without rollback; exposure follows the approved bound (10 attempts/7 days); unassociated outcomes are excluded |
| FR-A11Y-001 through FR-A11Y-011, AC-US5-001 through AC-US5-004, RISK-015 | Accessibility and localization tests | Guided, compact, fallback, keyboard, screen reader, RTL, script, region, plural, number, NFC, and approved browser fixtures | Every linked acceptance criterion passes |
| FR-SEC-002 through FR-SEC-005, FR-OBS-001 through FR-OBS-004, FM-AUTH-008, FM-SEC-001, FM-SEC-002, RISK-013 | Security and observability tests | Oversize input, approved rate and alert config, mapping conflict, fallback, and synchronization faults | Rejection, redaction, correlated signals, and alert behavior match requirements |
| FR-SEC-006, FR-SEC-007, CL-001, RISK-012 | Export and deletion property tests | Two owners and approved policy boundaries | Owner-only contribution and approved deletion outcome pass; orchestration is not implemented here |
| FR-COST-001, FR-COST-002, CL-002, RISK-014 | Capacity and cost tests | Approved CL-002 workload and approximately 1,000 first-year users | No paid AI/media calls; latency and runtime cost are reported against approved thresholds |
| DM-012, FR-EXP-014, FR-EXP-017, CL-003, FM-EXP-003, FM-EXP-005, RISK-008, RISK-018 | Experiment analysis tests | Low-sample, guardrail-failure, winner, inconclusive, exit-only, in-window completion, and out-of-window completion datasets | Approved decision policy is applied without guaranteed significance; exit never adds a second abandonment |

**Omitted Test Types**:

- AI evaluation tests are omitted because this feature uses no AI.
- Voice and media tests are omitted because this feature captures no voice or media.
- Android and iOS UI tests are omitted because native UI is out of scope.
- Executable `LearningUnit` tests are omitted because no `LearningUnit`, persistence model,
  migration contract, or fixture is created by this feature.
- Generalized analytics, offline queue, and data-rights orchestration tests are omitted
  because those platforms are outside this slice.
- Migration and backup-restore implementation tests are deferred until planning defines
  storage and the CL-001 policy is approved.
- No arbitrary code coverage percentage is required.

## Migration Requirements *(mandatory)*

**Data and Content**: This is the first `LanguageSet` feature. A new user starts without a
`LanguageSet`. The first valid save creates version `1`. Catalogue changes follow
FR-LS-012. No `LearningUnit` data exists or is migrated by this feature.

**Contracts and Clients**: Initial contracts use major version `v1` and screen schema `1`.
Compatibility behavior follows FR-SCR-010. The support window is **180 days** per CL-002.
No contract file or generated artifact is created during this specification revision.

**Deployment**: This feature introduces the first backend and web runtime capabilities.
Technical planning defines process boundaries, image structure, configuration, migration
execution, and rollback. Container-first rules apply. No deployment artifact is created
here.

**Rollback**: A later rollback design MUST preserve accepted `LanguageSet` versions,
idempotency outcomes, assignments, and exposures. If a prior runtime cannot read accepted
data or contracts, writes pause before rollback.

**Required Migration Tests**: Planning MUST define initial-empty, first-save,
catalogue-change, prior-client, deployment, and rollback fixtures after CL-001 and CL-002
are approved. No migration or backup fixture is created by this specification.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: One hundred percent of authentication, account-state, ownership,
  product-access, and required-consent fixtures return the specified typed result. Denied,
  unknown, or unavailable product access and unsatisfied, unknown, or unavailable required
  consent create zero new users, mappings, profile reads or disclosures, profile changes,
  assignments, and exposures.
- **SC-002**: Ten thousand randomized profile operations preserve DM-003 through DM-009
  with zero duplicate active versions.
- **SC-003**: Every client-capability fixture renders a compatible document or the exact
  safe local fallback.
- **SC-004**: Before operation expiry (**7 days**), one hundred exact retries of each offline
  mutation fixture create one logical result and at most one version. At or after expiry,
  one hundred uses return `operation_expired`, create or replay zero results, and never
  permit the identifier to become new again.
- **SC-005**: Deterministic assignment fixtures are stable, configured weights are exact,
  and assignment without render produces zero exposure.
- **SC-006**: Guided, compact, and fallback flows pass every approved keyboard,
  screen-reader, RTL, script, region, and normalization check.
- **SC-007**: At the approved CL-002 workload (**95% interactive within 2s, 99% saves within
  2s at 25 concurrent sessions**), compatible screens and profile saves meet the approved
  interaction and terminal-result thresholds.
- **SC-008**: Technical planning readiness is **true** now that all CL markers are approved.
  Public onboarding rollout requires product-access and required-consent gate in FR-AUTH-007.
  A/B activation additionally requires adult experiment-eligibility gate in FR-EXP-013.
- **SC-009**: Every offline exposure timing fixture produces the expected counted or
  diagnostic-only result. Zero offline fixtures use `receivedAt` without valid
  server-anchored evidence.
- **SC-010**: Every exit and completion fixture produces at most one experiment outcome.
  Completion and abandonment are mutually exclusive in every fixture.
- **SC-011**: Every analytics-ingestion outage fixture permits a valid `LanguageSet`
  mutation to complete without rollback. Unassociated outcomes contribute zero experiment
  results.
- **SC-012**: One hundred percent of ineligible, unknown, or unavailable adult
  experiment-eligibility fixtures with allowed product access and satisfied consent receive
  guided onboarding. They create zero assignments and exposures. Every fixture that
  submits valid language roles creates active `LanguageSet` version `1` under FR-LS-002.

## Assumptions

- The projected population is approximately 1,000 users in the first year.
- A trusted external identity provider issues JWTs. Provider selection occurs in planning.
- Firebase Authentication is a possible planning choice. It is not selected here.
- Product access and consent decisions are sourced from internal persisted policy data per CL-004.
- Adult experiment eligibility is sourced from IdP claims or internal age data per CL-004.
- The product is adult-only; known-child status is not evaluated.
- The eligibility boundary MAY remain an internal modular-monolith application contract.
  TypeSpec applies to it only if planning places it across a process, service, or external
  wire. Client-visible eligibility outcomes and typed API errors remain TypeSpec surfaces.
- A versioned language catalogue is a required input. Catalogue administration is outside
  this feature.
- There is no assumed data-rights service, generalized experiment platform, generalized
  analytics platform, or generalized offline platform.
- No `LearningUnit` or `LearningUnit` persistence fixture is required.
- Web is the first UI platform. Future Android and iOS clients consume shared contracts.
- All retention and deletion periods are centrally configurable (single source of truth for operations).
