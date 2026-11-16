# Verification contracts for Temporal campaigns

**Scope update 2026-11-16:** `simplification.md` supersedes conflicting requirements
below for unaccepted tasks. The following original scope is historical context.

Goal: prevent repeated correction loops caused by required tests being absent from
trusted validation, while retaining independent validation and review. T003 of
feature 006 is paused with an unaccepted continuation snapshot; preserve it and
do not resume or alter that campaign until this feature is ready. Historical
tasks and Temporal histories are immutable.

Each task must carry a versioned machine-readable contract of required checks,
resolved against a trusted catalog with bounded parameters and no shell. An
all-task preflight must identify missing, unresolvable or unsupported mandatory
verification before any executor is started. Catalog authority must be frozen
from a trusted revision, not from executor-controlled changes. Legacy frozen
campaigns must remain replay-compatible and cannot silently gain authority.

Trusted validators run checks on an immutable snapshot, record actual commands,
environment/toolchain, exit status and output, and bind evidence to snapshot and
contract digests. Tests reporting zero selected cases cannot be counted as proof.
Executor command history is a hint only, never trusted evidence. Browser, web,
Cargo and contract checks must be representable without arbitrary commands,
shell interpolation, untrusted npm scripts or unreviewed test runners gaining
authority. Model-generated changes to scripts/tests are untrusted code and must
remain sandboxed; distinguish trusted runner authority from the snapshot content.

When a reviewer or executor discovers a missing check, produce a bounded typed
request, validate against the frozen catalog and safe policy, and either perform
an auditable versioned amendment with fresh snapshot/evidence binding or pause
with an actionable explanation. Never silently loosen acceptance or execute an
untrusted arbitrary request. Repeated identical blocking findings with unchanged
code/evidence must stop boundedly with a clear operator diagnosis, retaining
exact continuation and without misclassifying genuine progress. Do not infer
completion from checkboxes. Preserve model confirmation, feature target ref,
review, commit, role isolation, and all production restrictions.

No production deploy, VPS, remote push, Firebase or infra changes are part of
this feature. Use the pinned Node version for the orchestrator and Node 24.18.0
for web; pinned Rust. No secrets, tokens or raw personal data in artifacts.
