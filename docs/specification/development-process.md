# Development process

Prefix `DEV`. This module describes how a planned feature is built: the local Temporal orchestrator in `agent-orchestration/`, which runs one
task at a time through an executor, trusted validation, an independent reviewer and a commit.
Coverage: [`002.md`](../../specs/031-current-state-baseline/coverage/002.md), [`003.md`](../../specs/031-current-state-baseline/coverage/003.md)
and [`007.md`](../../specs/031-current-state-baseline/coverage/007.md).

`src/workflows/` holds the Workflows, `src/contracts/` the types, `src/decode/` the decoders, `src/plan/` the plan binding and `src/client/`
the commands. Commands and settings are described in [`agent-orchestration/README.md`](../../agent-orchestration/README.md); when to use
the orchestrator, task size and the choice of models are in `AGENTS.md`. Rules for the executor and the reviewer are in `.agent/`.

## Boundaries

- **DEV-001**: The orchestrator is a developer tool. Product code does not depend on it, it stores nothing in a product database, and it
  never deploys. It runs only on the developer's computer; no server deployment of it exists.
- **DEV-002**: Temporal is the durable orchestrator. Workflow code is deterministic and every side effect runs in an Activity. A Workflow
  has one version: it contains no version branch, and a changed orchestrator is not required to continue an old campaign. The orchestrator
  is therefore changed only while no campaign runs or is paused.
- **DEV-003**: `.agent/` is the authority for executor and reviewer behaviour and for the report schemas; the orchestrator does not define
  product rules. A start accepts only agent policy `1.0.0` and orchestration policy `2.0.0`; another version is refused before Temporal is
  called, and the Workflow checks the orchestration policy again.
- **DEV-004**: Temporal runs from `agent-orchestration/compose.yaml`: an image pinned by digest with server 1.32.2, state in its own Docker
  volume and the ports 7233 (API) and 8233 (interface) published only on `127.0.0.1`. The namespace is `lewo-agent-dev`. The volume belongs
  only to Temporal and is never shared with a product database.
- **DEV-005**: Workers are separate processes, one per role, each with its own task queue: orchestration, workspace, executor, validation,
  report-validator, reviewer and commit. The orchestration Worker registers Workflows and no Activity; the others register only the
  Activities of their role. A publisher Worker is optional and is not started by default. If one required Worker stops, the runtime stops
  the others.
- **DEV-006**: The environment of a model process holds no Temporal setting, storage root, repository variable, Git credential or SSH agent.
  The commit Worker starts no model and holds no push credential. The Temporal container has no access to the
  Docker socket. All Workers run as the user of the developer, so the separation between them is made by the application, not by the
  operating system. The orchestrator sets no limit of processor use, priority or affinity for any process.

## Data

- **DEV-007**: Temporal history carries identifiers, digests, codes, counts and small metadata. Prompts, reports, logs, secrets, absolute
  paths and Temporal task tokens never enter it. A reference to an artifact or a workspace is an opaque token, not a path.
- **DEV-008**: Local data lives under `LEWO_STORAGE_ROOT` in separate directories per capability (`cap/…`) and per execution scope, whose
  directory names are hashed keys. Path traversal, a link that leaves the root and unsafe permissions are refused.
- **DEV-009**: An artifact is published atomically and named by a binding of its reference and the SHA-256 digest of its bytes. A consumer
  reads the bytes again and compares the digest before using them. Digests have one type per kind (artifact, snapshot content,
  authorization, source binding, evidence set, Activity input), and a decoder refuses a digest that is not 64 lowercase hexadecimal digits.
- **DEV-010**: The execution scope key is derived from the namespace, the Workflow identifier and the correlation identifier of the
  request; a caller cannot supply it. Every local idempotency key begins with it. A repeated Activity with the same key and the same input
  digest returns the stored result; the same key with another input digest fails with `orchestration_invariant_failed`.
- **DEV-011**: `repositoryKey` and `taskKey` are lowercase, delimiter-safe and limited in length. The correlation identifier is a UUID
  version 4, new for each task run of a campaign and for each rerun.

## Plan

- **DEV-012**: A campaign is bound to one plan: the file `specs/<number>-<slug>/tasks.md` at one exact Git commit. The bound plan holds a
  digest of each task definition and a digest of the whole plan. A later edit of the file, or a checked box in it, changes nothing in a
  running campaign.
- **DEV-013**: A plan has at most 512 tasks, 64 dependencies per task, 8 KiB of text per task, 2 MiB of source and 256 KiB of compact form.
  A duplicate or malformed task number, a missing dependency list or a task before the first phase refuses the whole plan.
- **DEV-014**: Each task belongs to the phase heading above it, `## Phase N: …`. The phase is part of the plan digest.
- **DEV-015**: Work done before the campaign is adopted only from `development-baseline.json` at the same commit as the plan. The baseline
  must name tasks of the plan and be closed under dependencies. It is never recorded as a completion made by the campaign.
- **DEV-016**: The campaign identifier is built from the repository key and the plan digest, so one plan has one campaign. A second start
  of a running or closed campaign is refused.
- **DEV-017**: The next task is the first one in plan order whose dependencies are complete, counted from the baseline and the completions
  of the campaign. Tasks run one at a time. No agent, command or resume can name, skip or reorder a task.
- **DEV-018**: Before a task starts, its definition is read again from the bound commit and its digest compared; a difference closes the
  campaign. The commit that defines the plan and the commit that the task starts from are separate values: the second is the tip of the
  target branch at the start and then the last commit of the campaign.

## Start

- **DEV-019**: `development:go -- <branch>` starts a campaign from the checked-out feature branch with a clean tree. It restarts a stale
  runtime, runs the preflight, starts or adopts the plan and cancels the campaign when it does not start from the tip of the branch.
- **DEV-020**: The preflight reads the plan and the baseline as the start does, resolves the declared checks of every task, checks the
  configuration of the Workers and the abilities of the chosen model commands, and calls no model. An unknown check, or a check that the
  declared scope of a task requires and the task omits, refuses the plan before any model starts.
- **DEV-021**: The runtime identity is a digest of the orchestrator source, its build settings and the model profile. A start requires
  running Workers with the same identity and a heartbeat not older than 30 seconds. The campaign keeps this identity, and it is checked
  again before each task; a different one closes the campaign.
- **DEV-022**: A process recorded in the runtime state is treated as ours only when its number and its start time both match. An unreadable
  state file stops the command: nothing is signalled or overwritten.
- **DEV-023**: The model profile names the backend (`codex`, `cursor` or `claude`), the model and the effort for the executor and for the
  reviewer. It holds no credential, can be changed only while the runtime is stopped, and an unknown or unavailable model is refused, never
  replaced. A Workflow or Activity input cannot choose a model.

## Task run

- **DEV-024**: `RunTaskWorkflow` loads the task, prepares a workspace, runs the executor, validates, assembles and checks the
  implementation report, prepares the review snapshot, runs the reviewer and checks the review. It ends as ready for commit, blocked,
  failed or cancelled, and never commits. The stages are the closed list `OrchestrationStage`.
- **DEV-025**: A task outside a campaign has the identifier `lewo:v1:<repositoryKey>:<taskKey>`. A second start is refused while it runs
  and after it closes. Only `workflow:rerun` runs a closed task again: it makes a new correlation identifier, takes the tip of the
  configured branch as the base, accepts neither from the caller and prints a record of the old and new runs.
- **DEV-026**: Each run has its own Git worktree at the exact base commit. It is removed when the run ends; a failed removal does not change
  the result of the run.
- **DEV-027**: The executor returns a structured draft or a blocker with evidence. It gets the exact text of its one task; the rest of the
  plan is only context. It cannot state a tree revision, mark a task complete or choose another task. Its list of executed commands is a
  description, never proof.
- **DEV-028**: The tree revision of the work is computed by trusted Git code over a private index and object store, and does not change the
  repository. After a blocked executor the workspace is measured in the same way.
- **DEV-029**: Validation runs the checks declared by the task and the checks selected from the changed paths: the policy check for
  `.agent/`, the type check and unit tests of the orchestrator, the web type check, unit tests, build and browser tests, the generated
  contract check, the Cargo checks of `backend/` and `git diff --check`. A command must belong to the closed catalogue or grammar and is
  started from an argument list without a shell; an unknown one cannot pass.
- **DEV-030**: Validation ends as passed, failed, blocked from outside or failed technically. A failed check leads to a correction and
  never to an implementation report. A check that cannot be started is an outside blocker. A check that ends by a
  crash closes the run with `orchestration_invariant_failed`. A check that changes the work, other than an
  output declared by the check, cannot pass. A check is stopped after its time limit, 15 minutes by default, and the task pauses.
- **DEV-031**: The implementation report is assembled by trusted code from the draft and the validation result. The validator Worker reads
  the bytes of every bound artifact again and checks the schema, the scope, the attempt, the source and the policy version before the
  Workflow continues.
- **DEV-032**: The reviewer works on an immutable snapshot of the measured tree under an authorization that binds the snapshot, the
  implementation report, the scope, the task and the review attempt. A new authorization is made for each review attempt; the snapshot
  itself may be reused. Any mismatch stops the run before the model is called.
- **DEV-033**: The reviewer is a new process without the history of the executor. It sees a read-only view of the snapshot and the ordered
  evidence set made by the validator, never the worktree. Codex runs under its sealed profile and Cursor inside bubblewrap; Claude has only
  read tools limited to the view. The reviewer cannot write, run commands or search the web.
- **DEV-034**: A review is accepted, requests changes or is blocked. A blocked implementation cannot be accepted. A review requests changes
  only for the blocking reasons of `.agent/policies/review.md`; other findings are recorded and do not stop the task.
- **DEV-035**: Policy `2.0.0` allows three corrections after the first pass, and three attempts to produce a readable result for the
  executor and for the reviewer in each pass. Each correction and each review runs in a new process. A re-review gets the findings of the
  previous one, and the review after the last correction may block only for hard reasons. This limit is the only protection against
  endless repetition; findings are not compared with each other. Numeric limits are not an input of the start.
- **DEV-036**: An infrastructure retry, an unreadable result, a correction and a rerun are counted separately; only a correction uses the
  correction limit. A model process that was started is never started again by a retry, although the provider may still have received a
  request that failed.
- **DEV-037**: An outside blocker has one or more codes of `environment_unavailable`, `external_prerequisite` and `normative_conflict`,
  sorted and without repetition. The same codes must stand in the source, the implementation report, the review and the result. Reaching
  the correction limit is a separate result, `correction_limit_exceeded`.
- **DEV-038**: A failed run has one code of the closed list `WorkflowFailureCode`. When several checks fail together, a digest mismatch
  comes before a revision mismatch, and that before an invariant failure. Failure evidence, when present, is a binding with a digest.
- **DEV-039**: A ready or blocked result must match the current scope, task, attempts, reports, evidence, snapshot and tree revision of
  the run. A result of an earlier attempt is refused. Combinations that make no sense, such as an accepted review with blocker codes, are
  refused by the types and by the decoders.
- **DEV-040**: Cancelling a task run ends it as cancelled, removes the workspace and the snapshot authorization, and never accepts the
  work. An already reached result does not change.
- **DEV-041**: An open task run answers queries for its status, stage, artifact references and attempt counts, and an open campaign for its
  status. The answers are for the operator and are not an input of any decision.
- **DEV-042**: Each model call is recorded with its role, backend, requested and observed model, effort, attempt and token usage. A value
  that the command did not report is recorded as unavailable or unproven, never as zero. `development:models -- audit` prints the record.

## Commit

- **DEV-043**: `CommitTaskWorkflow` commits exactly the accepted tree with one parent, the base of the task, and moves the configured
  branch only if it still points to that parent; otherwise it fails with `commit_ref_conflict`. It takes the tree from the result of the
  task run; a caller cannot give a tree, a branch, a message or an author. A repeated commit after a crash gives the same commit.
- **DEV-044**: The header of the commit is built from the plan and passes commitlint, with the task as `LEWO-<feature>-T<number>`. The body
  names the task, the execution scope and the accepted tree.
- **DEV-045**: When the target branch is checked out, its worktree is updated after the commit without losing local changes. If that is
  impossible or cannot be proven, the commit stays and the campaign pauses until the worktree matches the branch.
- **DEV-046**: A task is complete only after the commit of its accepted tree succeeds. The checked box and the baseline entry are written
  inside the task workspace by trusted code and become real with that commit. A report of the executor, passed checks, an accepted review
  or an edited checkbox do not complete a task.

## Campaign

- **DEV-047**: After a commit the campaign continues with the next task without a person. A pause is decided in this order: a
  worktree that does not match, a pause requested by the operator, the resource budget, the task limit, the phase boundary. By default the
  campaign pauses before a task of another phase; `--max-phases-per-run` lets it cross that number of phases less one, and
  `--max-tasks-per-run` pauses it after that number of tasks.
- **DEV-048**: A blocked task, and a failed one whose code is not listed next, pauses the campaign and keeps its completions. The codes
  `orchestration_invariant_failed`, `artifact_digest_mismatch` and `correlation_id_reused`, and every failure of the campaign itself, close
  it.
- **DEV-049**: Pause and resume take only the campaign identifier. A pause never interrupts a running task or commit. A resume runs the
  same task again as a new run, or continues with the already chosen next task, and cannot pass a budget or a mismatched worktree.
- **DEV-050**: A task that stops keeps a snapshot of its work. After a resume the work is restored when the task, the base commit and the
  policy are the same; a finished draft is used without a new model call, and passed checks count only when the required checks are the
  same and their logs verify. After an invalid report or a reached correction limit the model runs again on the restored work.
- **DEV-051**: A campaign can have a budget of model calls and of tokens. It pauses before the next task at 80 percent of a limit by
  default, and never stops a task in progress. A token limit is refused for a backend that cannot prove its usage. `development:budget`
  changes a limit without resuming the campaign.
- **DEV-052**: Between tasks the campaign continues as a new Temporal run that carries one compact checkpoint. A forged checkpoint or list
  of completions in a new start is refused, and a plan whose checkpoint could exceed the size limit is refused before its first task. A
  campaign survives a restart of the Workers.
- **DEV-053**: Cancelling a campaign during a task cancels the task. During a commit the commit is finished first and its completion is
  kept.
- **DEV-054**: `development:watch` prints each change of stage and a summary of each review, appends the findings of accepted reviews that
  did not block to `followups/<feature>.md` in the storage root, and saves the work of a stopped task as a branch `wip/<feature>/<task>-…`.
  It ends when the campaign closes or pauses, and starts, resumes and signals nothing.

## Publication and local data

- **DEV-055**: Pushing is not part of a campaign. `development:publish` is a separate command for a completed campaign. It pushes the exact
  last commit without force, optionally opens one pull request, and uses credentials that no other Worker has.
- **DEV-056**: `development:reset` clears the campaign data: it prints what it deletes and what it keeps, and deletes only when it is
  given the digest of that list. It refuses while a campaign is open, the runtime runs or a campaign worktree has unsaved changes. It keeps
  incidents, follow-ups, the model profile and the logins of the reviewer commands. Nothing else deletes stored artifacts and snapshots.
