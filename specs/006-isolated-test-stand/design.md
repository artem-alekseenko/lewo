# Isolated test document origin

Status: T001 design. This document is the implementation contract for the
nonproduction `test.lewo.app` document origin and the `lewo-test` binding.
T002 implements the registry, migration, and backend tests. T003 implements
frontend delivery. T004 implements the cross-origin integration suite. T005
records operator deployment checks. This design does not amend feature 004
requirements, ADR-0004, or ADR-0001, and it does not approve production legal
text.

Inspection of this revision found no `specs/005-*` tree. The development drafts
that exist are `specs/004-registration-account-policy/drafts/terms-of-service.md`
and `specs/004-registration-account-policy/drafts/privacy-notice.md`. Both are
labeled development drafts and are not approved for publication. They stay
unpublished. Approved-as-test-only fixtures below do not copy those drafts and
do not claim their digests.

## Inspected boundaries

These are the boundaries a later change has to extend. Production behavior of
each one stays in force for every process that is not the isolated pair defined
below.

### Legal source

`account_policy.documents.source` accepts only the anchored pattern in
`backend/migrations/account_policy/5001_account_policy.sql`:

```text
^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$
```

`www.lewo.app` is absent from that pattern. FR-015 and
`artifacts/rollout/policy-principal-producer-handoff.md` keep
`https://lewo.app` as the only application origin. `www.lewo.app` is
redirect-only and is not a second legal source. The same pattern is the
frontend navigation allowlist `LEGAL_HREF` in
`web/src/features/account/policy_client.ts`. `parsePolicy` may accept a
bounded `https` or `fixtures` source string, and `safeDocumentHref` returns a
URL only when `LEGAL_HREF` matches. `fixtures://` is not a navigable href.

The TypeSpec `DocumentSource` scalar
(`specs/004-registration-account-policy/contracts/v1/common.tsp`) bounds
length only. It does not authorize a new host. Host authority stays in the
registry selection and the frontend allowlist.

### Firebase issuer

ADR-0004 and FR-002: the backend verifies RS256 ID tokens locally against the
fixed Google certificate endpoint, with zero clock leeway. `aud` is the
configured project id. `iss` must equal
`https://securetoken.google.com/<project-id>` exactly.
`FirebaseVerifierSettings::new` rejects any other issuer or certificate URL.
Emulator tokens and custom tokens are not accepted on a production listener.
Issuer and subject used for policy come from the verified principal
(`AccountPolicyRuntime::synchronize`). Request bodies cannot supply them
(FR-010).

`LEWO_FIREBASE_PROJECT_ID` is process configuration
(`backend/crates/api_runtime/src/config/settings.rs`). An optional
`LEWO_FIREBASE_ISSUER_URL` is accepted by settings parsing only when the
verifier later finds exact equality with
`https://securetoken.google.com/{project_id}`.

The admin CLI digest issuer is the constant
`CANONICAL_FIREBASE_ISSUER` =
`https://securetoken.google.com/lewo-prod`
(`backend/crates/account_policy/src/application/admin.rs`). Runtime policy
keys use the verified token issuer
(`backend/crates/account_policy/src/interface/mod.rs`). The digest is
HMAC-bound to those original issuer bytes
(`backend/crates/account_policy/src/infrastructure/digest.rs`).

`LEWO_GUIDED_AUTH_COMPOSITION=test` is a different boundary. It installs
`ExactBearerTestVerifier` and is valid only on a loopback bind
(`backend/crates/api_runtime/src/composition/guided_application.rs`). It is
not a Firebase project and it does not select a document origin.

The k6 helper documents `lewo-test` as a non-production Firebase project id
(`deploy/k6-fixture/README.md`). That helper mints capacity-test users. It
does not publish legal documents and it does not satisfy this binding by
itself.

### Registry

`PolicySession::snapshot` selects one current row per purpose:

```text
DISTINCT ON (purpose) ... WHERE effective_at <= now
ORDER BY purpose, effective_at DESC
```

`registry_valid` is true only when that selection yields exactly two rows,
one `terms` and one `privacy`, both `approved` and `applicability = 'all'`.
Otherwise the returned document list is empty and access fails closed
(FR-012, FM-002). `approved` defaults to false. There is no approved legal
seed (5001 comment and the `reviewed_account_policy_migration_is_embedded_without_legal_document_seed`
assertion).

A later `effective_at` wins for that purpose. A row from another host, once
the CHECK allows it, would shadow the previous host if the query does not
filter by origin first.

Runtime may `SELECT` documents. Admin may `INSERT` documents. Neither role
may `UPDATE` or `DELETE` documents (5001 grants). Approval is fixed on the
inserted row. Migration retains ownership. No new grant is part of this
design.

### Migration

Owned account-policy versions are 5001 and 5002. 5002 is rights and deletion,
not document publication. The ledger is the embedded reviewed migrator.
Checksum mismatch and version mismatch fail closed. Re-running an applied
migration is the existing sqlx ledger behavior, not an application startup
migrator.

### Frontend trust

`VITE_FIREBASE_API_KEY`, `VITE_FIREBASE_AUTH_DOMAIN`,
`VITE_FIREBASE_PROJECT_ID`, and `VITE_FIREBASE_APP_ID` are inlined at build
time (`web/src/app/env.ts`). Missing values fail closed. FR-015 forbids
runtime web config and extra Firebase products. The public API key is not a
document-origin authority. Navigation uses `safeDocumentHref` only
(`web/src/features/account/AccountGate.vue`).

## Closed binding

One pure function constructs the document-origin binding from process
environment. HTTP handlers do not call it with request data. The function
reads only:

- `LEWO_DOCUMENT_ORIGIN_CONTEXT` (new; unset when absent);
- `LEWO_FIREBASE_PROJECT_ID` (already validated project-id grammar when the
  server has loaded settings);
- the issuer string already accepted by `FirebaseVerifierSettings`, or, for
  the admin process, the issuer derived below.

No CLI flag, header, cookie, query parameter, or JSON field can supply these
values. In particular, `context`, `documentOrigin`, `issuer`, `projectId`,
`firebaseProjectId`, `X-Lewo-Context`, and `X-Document-Origin` on a request
are ordinary untrusted input. Unknown account-policy body fields stay
rejected. A present known field that merely repeats a context name does not
switch the binding.

### Production binding

The binding is production when `LEWO_DOCUMENT_ORIGIN_CONTEXT` is unset or
exactly `lewo-prod`.

- Active source pattern, byte for byte the 5001 pattern:
  `^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$`
- Admin digest issuer: `CANONICAL_FIREBASE_ISSUER`
  (`https://securetoken.google.com/lewo-prod`).
- The production admin process does not read `LEWO_FIREBASE_PROJECT_ID` to
  choose that issuer. Existing admin environments keep working.
- Token verification is unchanged: the listener still verifies only the
  project id and issuer already configured for that process.
- `https://test.lewo.app/...` is never a current registry row and never a
  navigable production href.

`LEWO_FIREBASE_PROJECT_ID=lewo-test` without the context value does not
activate the test origin. The k6 project id stays a token-verification
setting only.

### Isolated lewo-test binding

The binding is isolated test only when all of the following hold:

- `LEWO_DOCUMENT_ORIGIN_CONTEXT` is exactly `lewo-test`;
- `LEWO_FIREBASE_PROJECT_ID` is exactly `lewo-test`;
- the issuer is exactly `https://securetoken.google.com/lewo-test`;
- `LEWO_GUIDED_AUTH_COMPOSITION` is unset (Firebase verification, not
  `ExactBearerTestVerifier`).

Any other combination fails closed at process start. The process does not
boot, and it does not fall back to the production origin or to a mixed
allowlist. Rejected examples:

- context `lewo-test` with project id `lewo-prod`, `demo-project`, empty,
  `lewo-test.evil`, or `LEWO-TEST`;
- context `lewo-test` with `LEWO_FIREBASE_ISSUER_URL` set to any value other
  than `https://securetoken.google.com/lewo-test`;
- context `lewo-test` together with `LEWO_GUIDED_AUTH_COMPOSITION=test`;
- context `test`, `production`, `lewo-prod `, or any other string.

On this binding:

- Active source pattern:
  `^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$`
- The pattern replaces the production pattern for selection and for
  navigation. It is not a union. `https://lewo.app/legal/...` is invisible
  to the test registry.
- Admin digest issuer for this process is
  `https://securetoken.google.com/lewo-test`, taken from the binding, not
  from argv.
- Certificate URL, RS256, `kid` handling, zero leeway, and rejection of
  emulator and custom tokens stay as in ADR-0004.
- The synthetic guided test verifier stays loopback-only and stays
  unwired from this binding.

`CANONICAL_FIREBASE_ISSUER` remains the production constant. The isolated
issuer is a second value returned by the binding constructor. Production
call sites that do not hold the isolated binding keep passing the constant.

## Registry selection

Selection filters on the binding's source pattern inside the current-row
query, before `DISTINCT ON (purpose)` chooses a winner. A newer row whose
source fails the active pattern cannot shadow a matching row and cannot
satisfy `registry_valid` by itself.

Production binding, given both of these current rows, selects the `lewo.app`
row:

- `https://lewo.app/legal/terms` at `effective_at = 1`, `approved = true`;
- `https://test.lewo.app/legal/terms` at `effective_at = 2`, `approved = true`.

Isolated binding selects the `test.lewo.app` row and ignores the
`lewo.app` row even when the production-origin row is newer.

If the filtered set is not exactly approved `terms` plus approved `privacy`
with `applicability = 'all'`, `registry_valid` is false and the response
document list is empty. That is the existing fail-closed registry outcome.

Exact version and digest acceptance is unchanged. A client still records
evidence against the exact current version and digest. Optional analytics and
marketing stay independent and stay uninitialized. A/B stays disabled. Email
Link stays absent. Billing stays absent.

## Migration contract for T002

Add `backend/migrations/account_policy/5003_test_document_origin.sql`. Do not
edit 5001 or 5002. 5003 only replaces the inline `documents.source` CHECK.

The replacement CHECK accepts a source that matches either anchored pattern:

```text
^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$
^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$
```

Look up the existing source CHECK in `pg_constraint` for
`account_policy.documents` and drop that one constraint. Do not drop
`purpose`, `approved`, `applicability`, or uniqueness constraints.

5003 contains no `INSERT`, no `UPDATE`, and no `DELETE`. It does not change
the `approved` default `false`. It does not grant `UPDATE`. It does not
mention `www.lewo.app`, `www.test.lewo.app`, service-account JSON, or a
Firebase web config. Existing rows match the first pattern, so the new CHECK
accepts them without a backfill.

The 5001 assertion that the embedded 5001 SQL has no document seed and still
contains `https://lewo[.]app/legal/` stays as written. T002 adds the
corresponding assertion for 5003.

Schema allowance is not registry acceptance. After 5003, a production-context
process still ignores `test.lewo.app` rows.

## Frontend contract for T003

Production builds keep today's `LEGAL_HREF` and keep calling it for
`AccountGate` links. A production build's active allowlist is only the
`lewo.app` pattern.

The isolated build is selected only when both inlined values are exact:
`VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test` and
`VITE_FIREBASE_PROJECT_ID=lewo-test`. The active allowlist is then only the
`test.lewo.app` pattern. A mismatch leaves every legal href unavailable and
does not switch the bundle to the production allowlist. There is no runtime
fetch of this switch.

The isolated UI shows a visible text marker that each linked document is a
non-production test draft, not an approved production legal text. The marker
is text in the document region, associated with the link, and is not conveyed
by color alone. Links still pass `safeDocumentHref`. `fixtures://` stays
non-navigable in both builds.

T003 runs `modern-web-guidance` before editing frontend code. This design
does not change frontend code.

Rejected hrefs in both builds include `http://`, a host other than the active
host, `www.test.lewo.app`, `test.lewo.app.evil.example`, userinfo, an
explicit port, a query, a fragment, a backslash, whitespace, a control
character, and a scheme-relative `//`. Matching is case-sensitive on the
host. Implementations do not IDNA-normalize or trim a source into acceptance.
The path character class stays the 5001 class; T002 and T003 do not tighten
or loosen it.

## Threat model

| Id | Boundary | Hostile action | Required outcome |
| --- | --- | --- | --- |
| TM-1 | Process start | Request field or header names the context, origin, issuer, or project | Binding ignores it. Production process keeps the production pattern. |
| TM-2 | Registry query | Newer `test.lewo.app` row inserted into a production-context database | Row is not the selected current document and cannot make `registry_valid` true. |
| TM-3 | Registry query | Newer `lewo.app` row present in an isolated-context database | Row is not selected and is not a test approval. |
| TM-4 | Startup pair | Context `lewo-test` with any other project id or issuer | Process refuses to start. Test origins stay inactive. |
| TM-5 | Startup pair | Project id `lewo-test` without context `lewo-test` | Token settings may still name that project. Document origin stays `lewo.app`. |
| TM-6 | Guided test auth | `LEWO_GUIDED_AUTH_COMPOSITION=test` combined with context `lewo-test` | Startup fails. Synthetic bearer does not approve test documents. Loopback restriction on the synthetic verifier stays. |
| TM-7 | Issuer separation | `lewo-prod` token presented to a `lewo-test` verifier, or the reverse | `invalid_token`. Principal keys differ because issuer bytes differ. |
| TM-8 | Admin digest | CLI `--issuer` or a request UID interpreted as authority | No such flag. Production admin keeps `CANONICAL_FIREBASE_ISSUER`. Isolated admin uses only the binding issuer. Diagnostics stay redacted. |
| TM-9 | Token verification | Emulator token, custom token, `none` algorithm, unknown `kid`, nonzero leeway, alternate certificate URL | Existing ADR-0004 rejection. This design does not add a test exception. |
| TM-10 | Frontend | API returns `https://evil.example/legal/terms`, `javascript:`, or the inactive origin | `safeDocumentHref` returns unavailable. Production bundle does not link `test.lewo.app`. |
| TM-11 | Approval laundering | Migration or fixture sets `approved=true` on a `https://lewo.app/...` row and labels it test approval | Migrations do not write documents. Approved-as-test-only rows use the test origin and the attribution below. Production context ignores them. |
| TM-12 | Shared secrets | Test process reuse of the production database URL or HMAC path | Operator isolation in the data section. Code does not guess production by hostname. Tests use ephemeral databases. Logs and reports contain no URL, HMAC, UID, or token. |
| TM-13 | Privilege | Runtime or admin `UPDATE` of `approved` | Grant set unchanged. Approval changes only by a new insert in the database the process is bound to. |
| TM-14 | Product surface | Email Link, analytics delivery, billing, or A/B activation added for the test origin | Those surfaces stay off. |

Fail-closed startup and an empty registry are the safe outcomes. A test-origin
row must not become a production legal document, and a production-origin row
must not become the isolated test document.

## Isolated data

The isolated process is a separate deployment from production `lewo-prod` /
`https://lewo.app`:

- its own PostgreSQL database, opened by the account-policy URL of that
  process;
- its own operation-digest HMAC file, so `ap1:` keys differ even for the
  same issuer and subject bytes;
- Firebase project `lewo-test` only, with authorized domain `test.lewo.app`
  on that project;
- a distinct build of the web app whose inlined `projectId` is `lewo-test`
  and whose auth domain is the test project's web auth domain.

Production Firebase project `lewo-prod` keeps authorized domain `lewo.app`.
Adding `test.lewo.app` to `lewo-prod` is outside this design and is not
required. `www.test.lewo.app` is not an application origin and is not a legal
source. T005 records live DNS, TLS, port, image, secret, and rollback checks.
This repository change does not write `config-cherryserver`, the VPS, DNS, or
Firebase Console.

The application does not invent a heuristic that classifies a database URL as
production. Protection in code is the binding pair, the origin filter, the
unchanged production admin issuer, and the prohibition on document seeds.
Pointing the isolated binding at the production database is an operator
error that T005 keeps closed; if it happened, production-origin rows would
still be invisible to the test registry, and test-origin rows would still be
invisible to a production-context process.

Evidence, entitlements, decisions, and documents are per database. The test
database starts from the same empty legal registry: 5001 inserts the beta
cutoff only, and 5003 inserts nothing.

## Approved-as-test-only fixtures

A row is approved-as-test-only only when every field below matches. These
rows are inserted by tests or by a later operator action against the isolated
database. They are not inserted by SQL migrations. `approved=true` on these
rows means the isolated test registry may select them. It is not production
legal approval and it does not approve
`specs/004-registration-account-policy/drafts/`.

Shared attribution on both rows:

- `locale`: `en`
- `applicability`: `all`
- `required`: `true`
- `approved`: `true`
- `controller`: `test-only-controller`
- `contact`: `test-only-contact`
- `operator_id`: `fixture:approved-as-test-only`
- `reason`: `approved-as-test-only; not production legal approval`

Terms row:

- `purpose`: `terms`
- `version`: `test-draft-terms-1`
- `digest`: `0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef`
- `effective_at`: `10`
- `source`: `https://test.lewo.app/legal/terms`

Privacy row:

- `purpose`: `privacy`
- `version`: `test-draft-privacy-1`
- `digest`: `fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210`
- `effective_at`: `10`
- `source`: `https://test.lewo.app/legal/privacy`

Versions and digests are synthetic. They intentionally differ from the
existing production-shaped fixtures `terms-v1` and `privacy-v1` at
`https://lewo.app/legal/terms` and `https://lewo.app/legal/privacy`. Those
existing fixtures stay approved only inside ephemeral tests of the production
binding. T002 does not retarget them at `test.lewo.app` and does not relabel
them as approved-as-test-only.

`operator_id` and `reason` fit the existing 128 and 512 character checks and
contain no email address, UID, token, or HMAC. Controller and contact are
non-empty because FR-012 rejects blanks. They are placeholders, not a
statement that a controller has approved production text.

## Precise tests

T001 specifies these tests. T002, T003, and T004 add them. Each test uses an
ephemeral database or an in-memory binding. None logs a bearer, UID, email,
database URL, or HMAC. Existing production-binding suites keep their current
assertions, including empty-registry fail-closed behavior, bare-token
rejection, verified-email necessity, and the 5001 no-seed assertion.

### T002 binding and registry

1. `production_binding_is_default_for_unset_and_lewo_prod` — unset context
   and context `lewo-prod` both yield the `lewo.app` pattern and
   `https://securetoken.google.com/lewo-prod`, including when the project id
   argument is `lewo-test` or `demo-project`.
2. `isolated_binding_requires_exact_pair` — context `lewo-test`, project id
   `lewo-test`, and issuer `https://securetoken.google.com/lewo-test` yield
   the `test.lewo.app` pattern and that issuer.
3. `isolated_binding_rejects_mismatched_pair` — each rejected startup example
   in the binding section returns the fail-closed error and does not yield a
   pattern.
4. `request_fields_cannot_construct_isolated_binding` — the constructor has
   no request parameter. A table of the field names in TM-1, passed through
   the account-policy HTTP body on a production-context server, does not
   change the selected origin and does not return a test source.
5. `production_selection_ignores_later_test_origin` — both rows in the
   registry-selection example exist; production context returns the
   `lewo.app` terms row; a lone test-origin pair leaves `registry_valid`
   false and documents empty.
6. `isolated_selection_ignores_production_origin` — the approved-as-test-only
   pair is `registry_valid` only under the isolated binding. The same pair
   under the production binding is not valid. An approved `lewo.app` pair
   under the isolated binding is not valid.
7. `admin_issuer_follows_binding_only` — production admin digest of a fixed
   synthetic subject uses `CANONICAL_FIREBASE_ISSUER`. Isolated admin digest
   of that subject uses the `lewo-test` issuer and differs. Parsing argv with
   an extra `--issuer` fails. Debug output contains `REDACTED` and does not
   contain the subject.
8. `migration_5003_allows_test_origin_without_seed_or_approval` — embedded
   5003 SQL contains both anchored patterns, contains no `INSERT` into
   `account_policy.documents`, contains no `approved` update, and contains
   no `www.`. Applying it on a database that already has a `lewo.app` row
   keeps that row. A second apply follows the ledger checksum rule. Inserting
   `http://test.lewo.app/legal/terms`, `https://www.test.lewo.app/legal/terms`,
   `https://test.lewo.app.evil/legal/terms`, `https://user@test.lewo.app/legal/terms`,
   `https://test.lewo.app:443/legal/terms`, `https://test.lewo.app/legal/terms?x=1`,
   `https://test.lewo.app/legal/terms#frag`, and a source containing whitespace
   fails the CHECK. `https://test.lewo.app/legal/terms` is accepted by the
   CHECK and is still ignored by the production binding.
9. `issuer_mismatch_stays_invalid` — a token whose `iss` or `aud` is
   `lewo-prod` fails verification on a verifier constructed for `lewo-test`,
   and the reverse also fails. Algorithm, certificate URL, and leeway
   assertions in the existing Firebase verifier tests stay in the suite.

### T003 frontend

10. `production_href_allowlist_unchanged` — `safeDocumentHref` on the
    production binding returns `https://lewo.app/legal/terms-v1` and returns
    unavailable for `https://test.lewo.app/legal/terms`, `https://evil.example/legal/terms`,
    and `fixtures://account-policy/terms-v1`.
11. `isolated_href_allowlist_is_test_origin_only` — the isolated build
    constants return `https://test.lewo.app/legal/terms` and return
    unavailable for `https://lewo.app/legal/terms`.
12. `mismatched_vite_pair_links_nothing` — context `lewo-test` with project
    id `lewo-prod` yields no legal href.
13. `isolated_document_is_marked_test_draft` — the rendered document region
    exposes the non-production test-draft text and a link whose href is the
    test origin. Keyboard focus reaches that link.

### T004 integration

14. One ephemeral production-context process and one ephemeral isolated
    process, with distinct databases and distinct HMAC secrets, show:
    verified email still required and still insufficient; consent against the
    exact current version and digest; issuer mismatch rejected; missing
    bearer rejected; the isolated registry accepting only the
    approved-as-test-only pair; the production registry accepting only the
    existing `lewo.app` fixture pair; neither process reporting the other
    origin's documents as current; no production-origin row flipped to
    `approved=true` by the isolated fixture.

Backend tests run on the repository Rust pin. Web tests run on Node 24.18.0.
T004 also runs the backend architecture check and the web test script those
toolchains already use for account-policy. A narrow new test does not replace
those suites.

## Out of scope for T001

T001 adds this design only. It does not add 5003, does not change Rust or
Vue sources, does not mark a task complete, and does not deploy. Production
`lewo.app` and `lewo-prod` configuration stay the configuration those
processes already use.
