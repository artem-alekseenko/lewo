## Format: `[ID] [P?] [Story?] Description`

- **[P]**: Parallelizable only when the task does not edit shared registration files at the same time as another task. Prefer parallel implementation files followed by a sequential registration task.
- **[Story]**: `[US1]`…`[US5]` on story-phase tasks only.
- Every task names exact path(s), cites refs, states depends, and has an observable completion condition.
- Every backend test task states the required exact quickstart test-function prefix.

### Trusted validation declaration

Tasks that need a deterministic gate beyond path-selected family checks declare it
on their task line using a closed, non-shell grammar:

```text
(validation: cargo-test:<target>[:<filter>]; tasks-generated-check; tasks-verify)
```

- `cargo-test` selects the `lewo_tests` integration target, optionally narrowed
  to an identifier-prefix filter.
- `tasks-generated-check` runs the generated-task freshness check.
- `tasks-verify` runs task structure and metadata verification.

The declaration is part of the Git-bound task definition, so its commands become
trusted validation gates. Do not put raw shell commands or prose command lists in
this marker; executor-reported commands remain descriptive evidence only.

---
