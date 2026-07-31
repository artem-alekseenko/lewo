# Agent policy package

## Why this directory exists

`.agent/` is a versioned policy package that turns informal implementation and
review agreements into stable, human-readable rules with machine-checkable
identifiers, report schemas, and a deterministic verifier.

It is the foundation for a future workflow:

```text
planner → executor → deterministic validation → reviewer → correction → commit
```

This package is **not** that orchestrator. It does not launch LLM agents, create
commits, open pull requests, or merge changes.

## What remains normative

Product and architecture authority stay outside `.agent/`. Sources are indexed in
`policy-set.json` under four classes:

| Class | Authority meaning |
| --- | --- |
| `authoritative_sources` | Normative power over product requirements or architecture decisions |
| `operational_sources` | Process/validation entry points; not product-requirement authority |
| `derived_artifacts` | Generator/emitter outputs; never competing normative sources |
| `validation_gates` | Scripts that check drift, regenerate aggregates, or verify this package |

Illustrative mapping for the current feature:

| Source | Class |
| --- | --- |
| `.specify/memory/constitution.md` | authoritative |
| Feature `spec.md`, `plan.md`, `research.md`, `data-model.md` | authoritative |
| Accepted ADRs under `adrs/` | authoritative |
| Editable task fragments + `tasks.md` | authoritative |
| TypeSpec `contracts/main.tsp` and `contracts/v1/` | authoritative |
| `quickstart.md`, `IMPLEMENTATION.md` | operational |
| Spec quality checklist `checklists/requirements.md` | operational |
| `contracts/README.md` (tooling / regeneration) | operational |
| `tasks.generated.md`, `contracts/generated/**` | derived |
| Task/contract/agent verifiers | validation gates |

`.agent/` policies **operationalize** process, evidence, and review criteria. They
MUST NOT redefine or weaken product requirements. `quickstart.md` and
`IMPLEMENTATION.md` are operational entry points, not product-requirement
authority. Checklists and contracts tooling READMEs are likewise operational only.

Authoritative TypeSpec paths MUST NOT include `contracts/generated/` and MUST NOT
be a parent path of any derived artifact path.

## How policies relate to task / ADR / spec

1. A task names paths, refs, depends, and acceptance conditions.
2. Executor and reviewer apply `.agent/policies/*` to decide allowed actions,
   required evidence, status, and verdicts.
3. When a policy cites constitution/ADR/spec, those documents remain
   authoritative for the product fact; the policy only states how the agent must
   behave with respect to that fact.
4. Conflicts among normative sources yield `blocked` (see `policies/core.md`).

## Executor: implementation report

After working a single assigned task, the executor emits JSON conforming to
`schemas/implementation-report.schema.json`.

Implementation status model (executor only):

| Status | Meaning |
| --- | --- |
| `completed` | Current implementation finished and required runnable gates passed; **not** independent review acceptance |
| `blocked` | External obstacle, missing prerequisite, normative conflict, or unusable environment |

Minimum expectations:

- record initial git state;
- map changes to requirements;
- list commands with status, `required` (boolean), exit code, and output refs;
- declare generated-artifact handling;
- list deviations and blockers;
- set `git.commit_created` to `false` by default.

Terminal success (`status: completed`) additionally requires:

- `commands` non-empty;
- at least one command with `required: true`;
- every required command `status: passed`.

Examples under `examples/` are **illustrative**. They do not claim that listed
artifact paths exist in the current checkout.

- `examples/implementation-report.completed.json`
- `examples/implementation-report.blocked.json`

## Reviewer: review result

An independent reviewer emits JSON conforming to
`schemas/review-result.schema.json`.

Review verdict model (reviewer only):

| Verdict | Meaning |
| --- | --- |
| `accepted` | Independent acceptance; only a reviewer may emit this |
| `changes_required` | Correctable blocking findings; only a reviewer may emit this |
| `blocked` | External/prerequisite/environment/normative blocker via non-empty `external_blockers` |

Minimum expectations:

- verdict is one of `accepted` | `changes_required` | `blocked`;
- every finding cites an existing `rule_id`;
- severity/blocking matrix: `critical`/`high`/`medium` → `blocking: true`;
  `low`/`info` → `blocking: false`;
- `accepted` requires empty blocking findings, empty scope violations, empty
  `external_blockers`, non-empty `commands_reviewed` with at least one
  `required: true`, and every required command `passed`;
- `changes_required` requires at least one blocking finding and empty
  `external_blockers`;
- `blocked` requires non-empty `external_blockers` (ordinary findings alone are
  insufficient);
- pure style preferences without a formatter/linter/maintainability invariant
  MUST NOT appear in `findings` at any severity.

Examples:

- `examples/review-result.accepted.json`
- `examples/review-result.changes-required.json`
- `examples/review-result.blocked.json`

## Command evidence limits

The verifier checks **internal completeness** of the command evidence listed in a
report or review result (required field present, terminal-success invariants,
status/exit_code/output_ref triad).

A future orchestrator MUST additionally compare the listed commands against the
command set derived from the task, checkpoint, and quickstart. A self-reported
command list alone does **not** prove that an executor skipped a required task
gate.

## End-to-end flow (manual today)

```text
task
→ implementation report (completed | blocked)
→ deterministic gates
→ review result (accepted | changes_required | blocked)
```

Automatic commit/merge is intentionally not implemented.

## Path conventions in `policy-set.json`

Every `path` entry MUST already be in canonical form:

- repository-relative;
- POSIX `/` separators only (no `\`);
- no `.` or `..` segments;
- no repeated `/`;
- no leading `./`;
- no trailing `/` (directories are listed without a trailing slash).

The verifier rejects non-canonical values; it does not silently rewrite them.
Rejected paths are never read (absolute paths, `..` escapes, and symlink escapes
outside the repository root).

## Adding a new rule

1. Choose the correct policy file and next free ID in that file's prefix
   (`RV-CORE-NNN`, `RV-IMPL-NNN`, `RV-REVIEW-NNN`, `RV-TEST-NNN`,
   `RV-CONTRACT-NNN`, `RV-MIG-NNN`, `RV-SEC-NNN`, `RV-GIT-NNN`).
2. Never reuse or reassign an existing rule ID.
3. Write an unambiguous rule: what is checked, what evidence is required, whether
   it is blocking, and which status/verdict applies.
4. Bump `policy_version` in `policy-set.json` (see versioning below).
5. Add/adjust examples only if needed for new report fields or verdict cases.
6. Run the verifier and its unit tests.

## Versioning

`policy_version` and `schema_version` are independent.

| Change | Version impact |
| --- | --- |
| Clarify wording without changing meaning | policy **patch** |
| Add a backward-compatible rule or optional field | policy/schema **minor** |
| Change verdict/status semantics, required fields, or an existing rule's meaning | **major** |

Additional constraints:

- existing rule IDs MUST NOT be reassigned to a different meaning;
- a removed rule ID MUST NOT be reused;
- changing only policy wording or the set of policy rules MUST NOT force a
  `schema_version` bump;
- review-result `policy_version` is a SemVer string that MUST match the current
  `policy_version` in `policy-set.json` (schema does not hard-code that value);
- initial versions are `policy_version: 1.0.0` and `schema_version: 1.0.0`.

## Machine-readable index

`policy-set.json` lists policy files, schemas, examples, and the four source
classes above. It does not duplicate full rule text.

## Verifier

From the repository root:

```bash
python3 scripts/verify-agent-policies.py
python3 -m unittest scripts.tests.test_verify_agent_policies
```

The verifier checks package integrity and cross-field invariants for this policy
package. It is not a general-purpose JSON Schema engine.

Optional:

```bash
python3 scripts/verify-agent-policies.py --agent-dir /path/to/.agent
```

## Non-goals

- LLM orchestration
- Automatic commits, PRs, or merges
- Parallel product-requirement document
- Weakening existing repository tests or CI gates
