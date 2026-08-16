# TA025 — Checked-out Target Ref Synchronization after Autonomous Commit

**Status:** TA025 accepted.

TA014–TA025 are **accepted**. TA025 is a control-plane correction discovered
after the first successful real autonomous product commit (correction passes
#1–#3 retained).

## Live incident (forensics)

| Item | Value |
| --- | --- |
| Campaign | `lewo:development:v1:lewo:318e5297416a1c20361ed48b267e9ef220e418cf05999482d3522defcf4ab506` |
| TA024 tip (pre-T097) | `376b63a1d5c00bfbf4c4b12ba10349b906266a27` |
| T097 autonomous commit | `6ba51c30bf06503c6cd583698fbafd28dcbf4d20` (`chore(agent): apply t097`) |
| T098 autonomous commit | `ca3e374387b4d5273506d17fa6bfa0fb2a409179` (`chore(agent): apply t098`) |
| TA023 / TA024 | live PASS |
| Defect | HEAD/ref advanced; index/worktree remained at previous product tree |
| Operator data loss | **none** |
| Campaign disposition | intentionally operator-paused at a safe boundary |

Do **not**: resume that campaign; rerun T097/T098; start T099 from it; push
Temporal history rewrite. Trusted adoption baseline advancement past T096 is a
separate operator step after this acceptance sync.

## Root cause

`CommitService.performCommit` creates the deterministic commit with
`git commit-tree` and advances the configured target ref with
`git update-ref <ref> <new> <old>` CAS. It did **not** update the index or
worktree of a checked-out target. When `refs/heads/main` is the primary
checkout, HEAD follows the symbolic ref to the new commit while
index/worktree stay at the previous tree.

## Protocol

1. Prove configured `targetRef == NEW` via
   `git show-ref --verify --hash <targetRef>` (settlement authority;
   worktree contents are never target-ref authority).
2. Enumerate worktrees: `git worktree list --porcelain`
3. Select unique entry with `branch == configured targetRef`
4. Containment: same `git-common-dir` realpath as configured repositoryRoot
5. If already coherent at NEW → `synchronized`
6. Else if index == OLD and worktree clean vs index →
   `git read-tree -u -m OLD NEW` (index lock; refuses dirty / conflicting
   untracked)
7. Else → typed `failed` (commit/ref retained)

Successful `not_required` / `synchronized` and every `coherent: true` proof
require `targetRef == expectedCommit`. Zero matching worktrees alone never
grants success when the ref drifted or is absent
(`checkout_target_ref_mismatch` / `checkout_unavailable`).

Resume Activity authority is frozen from CommitTask provenance:

- `sourceRepositoryKey` = DevelopmentRun plan repository key
- `targetRef` = exact `CommittedResult.targetRef` (settlement `commitTargetRef`)
- `expectedCommitRevision` = completion committed revision

Commit Worker config drift (`repositoryKey` / `targetRef`) yields
`checkout_configuration_mismatch` (campaign remains PAUSED). Worker config
never silently substitutes its ambient `targetRef` for the frozen input.

Cancellation during irreversible settlement: TA017 `cancelled-after-commit`
wins over TA025 `checkout_synchronization_required` pause (completion retained;
no next RunTask; no prove; no automatic ref rollback).

Under patch `ta025-checkout-target-sync-v1`, DevelopmentRun inspects the **raw**
CommitTask result via `hasExplicitCheckoutSynchronization` before compatibility
decode synthesis. ABSENT `checkoutSynchronization` is UNPROVEN (pause), while
explicit `not_required` / `synchronized` may advance. Legacy decode still
synthesizes `not_required` for pre-TA025 histories/caches only.

Never: `git add && git commit`; `reset --hard` over dirty state; delete
untracked; derive trusted tree from checkout; auto-roll target ref backwards.

## Campaign state machine

```text
RunTask accepted
  → CommitTask (commit-tree + update-ref CAS)
  → checkoutSynchronization outcome
  → TrustedTaskCompletion (always on committed)
  → if sync failed (TA025 patch): PAUSED checkout_synchronization_required
       → resume → proveCheckedOutTargetCoherent
       → loop until coherent
  → next task / Continue-As-New
```

Temporal patch: `ta025-checkout-target-sync-v1`.

## Coverage matrix

| # | Case | Coverage |
| --- | --- | --- |
| 1 | Clean checked-out target sync | `ta025-unit` |
| 2 | Live stale index reproduction + repair | `ta025-unit` |
| 3 | Dirty unstaged preserved | `ta025-unit` |
| 4 | Dirty staged preserved | `ta025-unit` |
| 5 | Untracked conflict preserved | `ta025-unit` |
| 6 | Concurrent modification TOCTOU | `ta025-unit` |
| 7 | Target ref not checked out | `ta025-unit` |
| 8 | Detached primary | `ta025-unit` |
| 9 | Linked worktree owns branch | `ta025-unit` |
| 10 | Crash/retry same OID | `ta025-unit` |
| 11 | Sync failure → pause; no next RunTask | `ta025-development-run.integration` |
| 12 | Successful sync → next task | `ta025-development-run.integration` |
| R1 | No checkout + ref == NEW → not_required | `ta025-unit` |
| R2 | No checkout + ref NEW→X → sync FAILED | `ta025-unit` |
| R3 | Target ref absent → fail closed | `ta025-unit` |
| R4–R6 | Resume prove: exact / mismatch / absent | `ta025-unit` |
| R7–R8 | Checked-out exact vs drifted ref | `ta025-unit` |
| R9 | Mismatch never rolls ref / hard-resets / deletes | `ta025-unit` |
| G | Target-ref mismatch → pause; operator restore → resume | `ta025-development-run.integration` |
| H | Worker targetRef drift (same OID) → remain PAUSED | `ta025-development-run.integration` |
| I | Cancel during settlement → cancelled-after-commit (no TA025 pause) | `ta025-development-run.integration` |
| F/G | Legacy ABSENT checkoutSynchronization → UNPROVEN pause; repair | `ta025-development-run.integration` |
| H2 | Explicit `not_required` advances (not conflated with ABSENT) | `ta025-development-run.integration` |
| A1–A6 | Resume Activity authority / config-drift / decode | `ta025-unit` |
| R | Pre-TA025 CommittedResult decode + presence helper | `ta025-unit` |
| R | Replay corpus (pre-TA025 histories) | `test:replay` |

## Roadmap

| Span | Status |
| --- | --- |
| TA014–TA024 | **accepted** |
| TA025 | **accepted** |
