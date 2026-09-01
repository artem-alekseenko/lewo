# TA015 coverage matrix

Maps Trusted Task Plan Authority (capability `003-agent-development-control-plane`)
acceptance scenarios to executable tests.

**Status:** accepted.

| # | Scenario class | Required result/invariant | Executable coverage |
| - | -------------- | ------------------------- | ------------------- |
| A | Valid bind from exact Git revision | `TrustedPlanSnapshot` + deterministic `planDigest` + ordered compact tasks | `ta015-unit` (A) |
| B | Repeat determinism | byte-identical snapshot / digests on re-bind | `ta015-unit` (B) |
| C | Working-tree drift after bind | resolve still reads bound revision | `ta015-unit` (C) |
| D | Definition modification in new commit | `definitionDigest` + `planDigest` change | `ta015-unit` (D) |
| E | Checkbox semantics | `[ ]`/`[x]` identical digest; content change differs | `ta015-unit` (E) |
| F1 | Duplicate taskKey | fail closed `duplicate_task_key` | `ta015-unit` (F) |
| F2 | Malformed Speckit-looking id (`T12`/`TABC`/`t001`/`T01A`/`T-001`/`T_001`/`T001a`/`T12foo`/`T001@`) with valid peer | fail closed `malformed_task_key` (no silent skip) | `ta015-unit` (F, K4) |
| F3 | Ambiguous Speckit syntax | fail closed `ambiguous_task_syntax` | `ta015-unit` (F) |
| F4 | Ordinary non-Speckit checklist (incl. T-words like `Test …`) | ignored; valid tasks still bind | `ta015-unit` (F, K4) |
| G1 | Locator security | reject absolute / `..` / empty / invalid | `ta015-unit` (G) |
| G2 | Missing blob / non-blob object | fail closed | `ta015-unit` (G) |
| H1 | Corrupted `definitionDigest` (planDigest recomputed) | resolve `definition_digest_mismatch` | `ta015-unit` (H) |
| H2 | Stale/wrong `planDigest` after compact mutation | `plan_digest_mismatch` on integrity / resolve / eligibility | `ta015-unit` (H) |
| H3 | Corrupted `dependsOn` | integrity/eligibility reject; resolve row proof rejects self-consistent forgery | `ta015-unit` (H) |
| H4 | Corrupted `ordinal` | same as H3 for ordering authority | `ta015-unit` (H) |
| I | Eligibility | depends + ordinal; no re-select; malformed completions rejected | `ta015-unit` (I) |
| J | All configured bounds | every `PLAN_BOUNDS` entry has boundary-pass + boundary-fail | `ta015-unit` (J) |
| Imm | Git immutability | commit A definition survives WT + tip advance | `ta015-unit` (immutability) |
| UTF8 | Invalid UTF-8 Git blob | fail closed `plan_invalid_utf8` (no silent normalize) | `ta015-unit` (invalid UTF-8) |
| K1 | `git replace` A→B | bind/read exact A still yields physical A definition | `ta015-unit` (K1) |
| K2 | Post-bind replace add/remove/change | already-bound A snapshot resolution unchanged | `ta015-unit` (K2) |
| K3 | Promisor / lazy fetch | `GIT_NO_LAZY_FETCH=1`; missing promised blob fails closed; no local materialization | `ta015-unit` (K3) |
| K4 | Ordinary T-word vs malformed Speckit IDs | `Test`/`Testing`/`Tomorrow`/`Write`/`Buy` ignored; digit-led suffixes `T001a`/`T12foo`/`T001@` + prior malformed forms fail closed | `ta015-unit` (K4) |

## Focused test command

```bash
npx tsc -p tsconfig.test.json
node --test dist-test/test/ta015-unit.test.js
```

## Implementation decisions (authoritative for TA015)

### Supported Speckit syntax

Single-line task entries only:

```text
- [ ] T123 [P]? [USn]? <instruction…> (depends: none|Taaa[, Tbbb…]) …
- [x] T123 …
- [X] T123 …
```

- **Candidate detection** (Speckit-looking ID token after checkbox; separate from
  valid `T[0-9]{3,}`):
  - `T[0-9]\S*` — uppercase `T` + digit-led non-whitespace token
    (`T12`, `T001a`, `T12foo`, `T001@`, `T01A`, …)
  - `t[0-9]\S*` — lowercase `t` + digit-led non-whitespace token (`t001`, …)
  - `T[-_]\S+` / `t[-_]\S+` — separator forms (`T-001`, `T_001`, …)
  - `T[A-Z][0-9A-Z._-]*` — all-uppercase malformed-ID form (`TABC`); excludes
    Title-Case prose (`Test`, `Testing`, `Tomorrow`)
- **Full grammar** (narrow): valid `T[0-9]{3,}` + ordered markers + depends.
- Malformed Speckit-looking candidates fail closed (`malformed_task_key`);
  valid id + broken remainder → `ambiguous_task_syntax`.
  Digit-led tokens with trailing junk (`T001a`) must not silently disappear.
- Checkbox is parsed then **excluded** from canonical authority.
- Marker order is fixed: id → optional `[P]` → optional `[USn]` → instruction.
- Exactly one `(depends: …)` marker required; `none` means empty `dependsOn`.
- Non-task Markdown ignored; Speckit-looking broken lines fail closed.
- Out-of-order leftover markers at instruction start fail closed.

### taskKey mapping

```text
Speckit T123  →  orchestration taskKey t123
```

Uses existing `KEY_PATTERN` after lowercasing. Max mapped length = `KEY_MAX_LENGTH`
(64) ⇒ max Speckit digit count = 63. No silent rename. Duplicates fail closed.

### Canonicalization

- Version: `task-definition/speckit-v1`
- Checkbox excluded; `[P]`, story, instruction, and dependsOn included.
- Digest: `sha256(UTF-8 canonical JSON)` branded `task-definition`.

### Plan digest / integrity

- Version: `task-plan/v1` (legacy compact rows without `phaseKey`)
- TA028 extends new binds to `task-plan/v2` with required per-task `phaseKey`
  (`phase-{n}`); mixed presence fails closed. See `TA028-coverage.md`.
- Preimage: schemaVersion, sourceRepositoryKey, planSourceRevision,
  sourcePlanLocator, ordered tasks `{taskKey, definitionDigest, dependsOn, ordinal[, phaseKey]}`
- Excludes `planDigest` itself.
- Branded `task-plan`.
- `assertTrustedPlanSnapshotIntegrity(plan)` recomputes digest and requires
  equality before trusted consumers (`resolveTrustedTaskDefinition`,
  `selectEligibleTask`) use manifest fields.
- Resolver additionally proves the compact row
  `{taskKey, definitionDigest, dependsOn, ordinal[, phaseKey]}` against the exact Git parse.

### Git seam

```text
repositoryKey → ConfigRepositoryRegistry
exact full commit planSourceRevision
repo-relative sourcePlanLocator
trusted env:
  GIT_NO_REPLACE_OBJECTS=1
  GIT_NO_LAZY_FETCH=1
  GIT_OPTIONAL_LOCKS=0
  GIT_TERMINAL_PROMPT=0
  GIT_CONFIG_NOSYSTEM=1
  GIT_CONFIG_GLOBAL=/dev/null
  GIT_CONFIG_SYSTEM=/dev/null
→ git cat-file -t/-s/-p <commit>:<locator>
→ TextDecoder("utf-8", { fatal: true })
```

Working tree is never post-bind authority. Malformed UTF-8 fails closed.
`refs/replace` cannot rewrite named objects. Missing promisor blobs fail closed
without contacting a remote / materializing objects.

### Bounds

| Bound | Value | Semantics |
| ----- | ----- | --------- |
| max tasks | 512 | parsed Speckit tasks |
| max depends/task | 64 | explicit depends entries |
| max locator bytes | 512 | UTF-8 bytes of full locator |
| max locator segment | 128 chars | additional path-segment ceiling (512 still reachable) |
| max source file bytes | 2 MiB | Git blob size before decode |
| max compact manifest bytes | 256 KiB | `task-plan/v1` or `task-plan/v2` serialization |
| max instruction bytes | 8 KiB | full parsed instruction **including** `(depends: …)` |
| max taskKey length | 64 | existing `KEY_PATTERN` / mapped Speckit id |
| max phase number | 9999 | source `## Phase N:` → `phase-{n}` |
| max phaseKey length | 64 | same `KEY_PATTERN` cap as taskKey |

### Eligibility (pure)

`selectEligibleTask({ plan, completed })` — no persistence. Verifies
`planDigest` first. Completions must cite plan taskKeys with exact manifest digests.

## Non-goals (not covered as product features)

| Item | Reason |
| ---- | ------ |
| `DevelopmentRunWorkflow` / TA016 | implemented separately — see `TA016-coverage.md` |
| `RunTaskWorkflow` / `CommitTaskWorkflow` invocation | execution plane remains `002` |
| TrustedTaskCompletion persistence | TA017 |
| planId / plan registry / database | forbidden by 003 ADR |
| Full task bodies in Temporal snapshot | remain in Git |

## Security checklist evidence

| Check | Evidence |
| ----- | -------- |
| Malformed Speckit-looking rows cannot disappear silently | F2 / K4 |
| Ordinary non-Speckit T-word checklist rows are not misclassified | F4 / K4 |
| WT `tasks.md` never post-bind authority | C + immutability |
| `planDigest` corruption detected before manifest consumption | H2 |
| `dependsOn` corruption cannot alter eligibility | H3 |
| `ordinal` corruption cannot alter eligibility | H4 |
| Exact Git resolver proves compact row + definition | H1/H3/H4 + C |
| Replacement refs cannot rewrite exact Git authority | K1 / K2 |
| Missing promisor objects cannot trigger remote fetch | K3 |
| Invalid UTF-8 cannot be normalized into authority | UTF8 |
| Locator cannot escape | G |
| Duplicate IDs fail closed | F1 |
| Missing/invalid Git object fails closed | G2 |
| Every declared bound has pass/fail evidence | J |
| No full task bodies in compact snapshot | A |
| No database | module is pure + Git read only |
| No remote network dependency | local `git` argv only + `GIT_NO_LAZY_FETCH` |
| No untrusted AI authority | parser/digests are trusted code |
| TA016 | see `TA016-coverage.md` (**accepted**) |
