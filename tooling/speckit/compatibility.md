# LEWO new task plan compatibility v1

From the repository root with Node from `agent-orchestration/.nvmrc` and the
package's locked dependencies already installed (any npm version), run

```sh
./scripts/speckit-check-plan specs/004-example/tasks.md
./scripts/speckit-check-plan specs/004-example/tasks.md --json
```

Select a single actual working-tree plan explicitly. The launcher resolves
relative NodeNext imports in the package's source tree to their TypeScript
files using pinned Node's in-memory type stripping. No compiled output,
provisioning, Git command, feature pointer, lifecycle manager, network or
Temporal runtime is required. The imports include Git-capable authority
modules, but the check supplies no frozen repository and calls no Git seam.

## Contract

Exit 0 means PASS, possibly with warnings. Exit 1 means FAIL. Exit 2 means
ERROR (usage, runtime, read or internal failure). JSON mode emits one object
on stdout. ERROR has status, code and message. A verification result has

| Field | Meaning |
|---|---|
| policy, mode, verificationAuthority | lewo/speckit-compatibility/v1, working-tree, verification-authority/ordinary-checks-v1 |
| locator, sha256 | Repository-relative locator and sha256-prefixed digest of the original bytes. Null when unavailable, e.g. no digest for oversize input |
| status, taskCount | PASS or FAIL and number recognized, null if parsing didn't succeed |
| layers | input, coverage, parser, admission and structure each passed, failed or not_run |
| diagnostics, omitted | Ordered findings and number beyond the first 64 per layer. All errors affect status even if omitted |
| trustedGitBinding, executionAuthorized, semanticCompletenessEstablished, validationPassedEstablished | Always false |

Findings have code, severity (error or warning), layer and message (up to
512 UTF-16 units). Optional line is one-based. Optional task, dependency and
validation identify the affected items (untrusted token excerpts capped at
64 for task and 160 for validation). Document findings precede numbered
lines, then sort by code with stable ties. Parser errors retain their codes
and document location. Admission preserves failure notes in
`declared_check_failure`. Treat all strings as data, escape for the destination
and avoid logging sensitive inputs. Never evaluate output as shell or HTML.

A future Converge caller can consume JSON plus exit status or call synchronous
`verifyNewSpeckitPlan(bytes, locator)` from `src/plan/compatibility.ts` with
stable bytes and a canonical locator. Check the version, authority, locator,
digest and PASS. Recheck changed bytes. Fail closed on exceptions, malformed
output, unknown versions or unsuccessful layers. Never create completion
evidence from a checkbox or gate result. No activation or integration is
installed.

## Source coverage and representation

The parser receives all decodable, bounded text unchanged, including hidden
rows, BOM and NUL. Parser failure prevents admission and structure. Raw
coverage can still find suspect lines. On parser success each suspected row
must match the next ordinal's source ID, parsed markers and entire instruction
reconstructed with the canonical prefix. Only checkbox case/state and parser
trailing whitespace are ignored for this comparison. This scanner cannot
construct tasks, interpret dependencies or decide identity validity.

| Source | Decision |
|---|---|
| Column-one `- [ ] T001 [P] [US1] Do work (depends: none) (validation: web-build)` | Accept. Markers optional in this order, single ASCII prefix spaces, nonempty instruction. Lower or upper x also accepted |
| Test the feature manually in a checklist | Ignore. A bracketed checkbox of any width through the first closing bracket needs a T/t token starting with a digit or separator after T, bare T/t, an uppercase T code, or reserved syntax |
| Indentation, tabs, omitted or alternative bullet, invalid checkbox, numeric list, bullet plus T-digits without checkbox | Reject unmatched candidates with ignored_task_row or invalid_task_row_representation. Supported bullets are dash, star, plus, • and decimal followed by dot or closing parenthesis |
| H1/H2 with leading whitespace (including tabs), quotes, fences or HTML comments | Reject ambiguous_phase_boundary at the source line, including unrelated headings that could end membership. H3–H6 remain nested |
| H2 Phase candidate with missing, extra or non-ASCII separator space after the hashes | Reject ambiguous_phase_boundary. Ordinary column-one H1/H2 and canonical phase syntax remain parser responsibilities |
| Leftover reserved marker at the start of a parsed instruction | Reject invalid_task_row_representation. Recognized markers, their order and duplicates remain parser responsibilities |
| Task rows in backtick or tilde fences (3+), leading quote markers, HTML comments | Reject ambiguous_task_context. Fence closes with matching character and at least opening length, then whitespace only |
| Declaration on next line or following blank/indented continuation | Reject continuation_metadata. A nonblank unindented noncandidate ends continuation tracking |

The scanner uses the existing ATX classifier on the visible heading and
checks the authority's phase candidate prefix. It never assigns phase IDs.
A displaced heading can leave a historically valid same-phase warning in
the report. The independent coverage error still fails the plan.

Checkbox suspicion scans only a single source-bounded line, without a
checkbox length limit. Empty, whitespace-only and invalid labels before
a suspect token are checked even after unrelated prose. A closed bracket
is needed for this path. Missing delimiters and arbitrary damaged Markdown
are outside this guarantee.

After valid markers have been consumed, reserve an initial bracketed P
(case insensitive), uppercase US with a contiguous suffix (including
`[USfoo]`), or a case-insensitive US with optional digits that may start
with a dash or underscore. Whitespace around labels and inside numeric
forms cannot conceal a marker. An unclosed leading P or US-number token
followed by whitespace also triggers suspicion. Links with immediate
parenthesized destinations and bracketed reference labels are allowed,
except when the second label itself looks like P or US plus digits
(e.g. `[P][US1]` is ambiguous). Ordinary `[User guide]`, `[US policy]`
and later bracketed prose are unaffected. Use prose before a literal
reserved label at the start of an instruction.

This conservative subset omits arbitrary HTML, tables, list nesting rules,
escaped delimiters, setext headings and full CommonMark parsing. Mixed
presentation constructs can be ambiguous. Keep examples outside executable
plans and extract standalone rows from prompts. Plain prose on another line
cannot extend a task and its author's intent cannot be inferred.

## Execution metadata

| Form | Decision |
|---|---|
| Final ` (depends: none) (validation: web-build; web-test-unit)` | Require both lowercase labels, ASCII spaces as shown, no parentheses in values. The parser trims dependency entries. Admission trims semicolon-separated validation entries and checks one through sixteen nonempty entries |
| Omission, duplicate declaration, reversed order, trailing text, nesting, unmatched opener, extra reserved fragments, wrong case | Fail via parser, admission or malformed_metadata / missing_validation. Check openers independently of the suffix |
| `(scope: web/)`, `(priority: high)` | forbidden_scope_metadata, unsupported_metadata. Parenthesized ASCII word/dot/hyphen key followed by colon, including optional surrounding whitespace, is reserved |
| Ordinary balanced parentheses, `(https://example.org)`, inline code | Prose allowed. Colon followed by // is exempt for URLs. Inline code provides no escape for declaration syntax. Keep colon-bearing literals such as mailto outside key-shaped parentheses |
| Repeated prerequisite or trimmed validation | duplicate_dependency or duplicate_validation. Original order and multiplicity reach authority unchanged |

The parser owns task IDs, membership, required dependencies, unknown/self
references, cycles and bounds. Populated phases must be phase-1, phase-2,
and so on in document order. Empty headings contribute no populated ordinal
but remain subject to parser syntax and uniqueness. H1 and unrelated H2 end
membership, H3–H6 stay nested. No title taxonomy or numeric task sorting.
Compare parsed ordinals and phase keys. Earlier prerequisites are allowed.
A later one in the same phase earns forward_same_phase_dependency because
prerequisite-first order is clearer. A later phase fails with
forward_cross_phase_dependency even when the historical DAG admits it.

Ordinary admission uses lewo and the existing verification constant, canonical
definitions, registry, parameter grammar and mandatory resolution. The gate
never runs declared checks. Execution needs separate trusted inputs, resources
and authorization. A recognized identity proves neither relevance nor success
and cannot replace artifact-family checks. Historical fallbacks do not meet
the explicit declaration requirement. No historical parser, supervisor,
binding, workflow or digest path calls this gate.

Analyze and authorized review still assess scope, path and requirement
traceability, observable acceptance criteria, atomic generated changes,
security, AI evaluation, test relevance and other architecture obligations.
Approximate sizing guidance has no semantic enforcement here.

## Bounds and trust

Use canonical relative locator syntax (512 bytes, safe ASCII segments up to
128 characters, no dot segments) from the existing locator helper. Paths are
relative to the launcher's repository, independent of cwd. Use a trusted
local POSIX checkout, launcher, runtime and dependencies. Parent components
are checked for symlinks. A regular leaf is opened without following links
and nonblocking, compared by device and inode, read once through a bounded
descriptor and checked for size and change time. This does not isolate hostile
concurrent parent replacement, mounts, hard links or a compromised environment.

The 2 MiB source ceiling applies before decoding. Require strict UTF-8 without
BOM, LF or CRLF (mixed permitted). Reject bare CR, VT, FF, NEL, Unicode line
and paragraph separators and NUL. Parser limits include 512 tasks, 64
prerequisites per task and 8192 instruction bytes including suffixes.
Measure the canonical compact body with authoritative definition digests and
reserve 64 ASCII revision bytes against 256 KiB. This can reject up to 24
bytes earlier than a 40-digit revision. No revision or plan digest is issued.
Only later trusted Git binding can establish the real revision, blob,
canonical snapshot and plan digest. Execution authorization remains separate.
