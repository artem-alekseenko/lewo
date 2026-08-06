# TA013.1 — Production containment substrate coverage

This file distinguishes what is **executable in this pass** versus what is
**deliberately deferred** inside the TA013 roadmap phase (TA013.2 / TA013.3).

TA013 remains one roadmap phase. This pass does **not** mark TA013 complete.

## Executable in this pass

| Concern | Status | Evidence |
| --- | --- | --- |
| Production runtime mode (`LEWO_RUNTIME_MODE`) | **executable** | `ta013-unit.test.ts` |
| Production capability-root validation | **executable** | `ta013-unit.test.ts`, `runtime/capability-roots.ts` |
| Role capability config isolation | **executable** | role `*RuntimeConfig` types + `ta013-unit.test.ts` |
| Artifact multi-root read/write authority | **executable** | `FilesystemArtifactStore` + `ta013-unit.test.ts` |
| Multi-root missing-vs-corrupt (fail closed) | **executable** | `ta013-unit.test.ts` (unsafe/dangling/non-regular/ambiguous) |
| Private Git object DB TreeRevision measurement | **executable** | `git-workspace.ts` + `ta013-unit.test.ts` |
| Snapshot without common-object persistence | **executable** | `measureAndArchiveWorktreeTree` + `ta013-unit.test.ts` |
| Worktree add/remove metadata mutation inventory | **executable** | `ta013-unit.test.ts` |
| mTLS config/factory + exact key modes | **executable** | `runtime/temporal-connection.ts` + `ta013-unit.test.ts` |
| Shared connection bypass regression | **executable** | `ta013-unit.test.ts` (workers/client source scan) |
| Fail-closed startup config | **executable** | loaders fail before `Worker.create` / client connect |
| Preserved TA001–TA012 behavior | **executable** | existing unit/integration/replay suites |

## Deliberately deferred inside TA013

These remain TA013.2 / TA013.3 (not future roadmap phases beyond TA013):

| Concern | Deferred to |
| --- | --- |
| Ansible roles/playbooks | TA013.2 |
| **Global capability-root map validation** (cross-role alias / ancestor checks before install/restart; executable + idempotent) | TA013.2 |
| Unix users/groups | TA013.2 |
| systemd service units / write-path rules from worktree metadata evidence | TA013.2 |
| bind/read-only mounts of capability roots | TA013.2 |
| nftables/egress proxy policy | TA013.2 |
| executor child OS sandbox | TA013.2 |
| cgroups/resource limits | TA013.2 |
| Temporal production Compose (`temporalio/server`) | TA013.2 |
| schema migration job | TA013.2 |
| secret provisioning/rotation | TA013.2 |
| backup/restore | TA013.3 |
| retention timers | TA013.3 |
| metrics/log shipping | TA013.3 |
| upgrade/rollback procedure | TA013.3 |
| replay-gated deployment automation | TA013.3 |

## Notes

- This change is the **containment substrate** for subsequent Ansible/systemd
  enforcement: capability roots are the filesystem contract for later mounts.
- `LEWO_STORAGE_ROOT` remains a **development-only** derivation parent; production
  rejects it as sole filesystem authority.
- Runtime Workers only see their role's capability roots; cross-role alias
  detection belongs in the central Ansible deployment model (TA013.2), not by
  broadening Worker env visibility.
- No TA001–TA012 durable Workflow / Event History contracts were changed.
