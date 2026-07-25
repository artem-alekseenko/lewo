## Format: `[ID] [P?] [Story?] Description`

- **[P]**: Parallelizable only when the task does not edit shared registration files at the same time as another task. Prefer parallel implementation files followed by a sequential registration task.
- **[Story]**: `[US1]`…`[US5]` on story-phase tasks only.
- Every task names exact path(s), cites refs, states depends, and has an observable completion condition.
- Every backend test task states the required exact quickstart test-function prefix.

---

