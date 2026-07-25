# Task Source Fragments

Split files in this directory are the **canonical editable task sources** for feature
`001-language-profile-onboarding`.

## Document roles

| File | Role |
| --- | --- |
| [`../tasks.md`](../tasks.md) | Compact implementation entry point for agents |
| `tasks/*.md` | Editable source fragments (this directory) |
| [`../tasks.generated.md`](../tasks.generated.md) | Generated full view — **do not edit manually** |

## Editing workflow

1. Edit the relevant source fragment in `tasks/` (usually one phase file).
2. Regenerate the full document:

   ```bash
   python3 scripts/tasks/generate-language-profile-onboarding-tasks.py
   ```

3. Verify structure:

   ```bash
   python3 scripts/tasks/generate-language-profile-onboarding-tasks.py --check
   python3 scripts/tasks/verify-language-profile-onboarding-tasks.py
   ```

## Conventions

- One task must remain inside a single phase file.
- Task IDs (`T001`–`T332`) are global across the entire feature.
- Moving a task between phases requires updating `summary.md` and checking the
  dependency graph in `dependencies.md`.
- Do not edit `tasks.generated.md` directly; always regenerate from sources.
- After changing task checkboxes in phase files, update the status table in
  [`../tasks.md`](../tasks.md) before running the verifier.

## Tooling checks

- The generator and verifier can be run from any directory inside the repository.
- [`manifest.txt`](manifest.txt) has a fixed composition and order; changing the manifest
  layout requires an intentional tooling invariant update, not only regeneration.
- Manifest entries must not be symlinks; symlinks are rejected in any path component
  of a manifest entry.
- Task tooling control paths reject symlinks in any path component from the repository
  root through the feature directory, `tasks/`, `manifest.txt`, `tasks.generated.md`,
  and `tasks.md` — including intermediate parents, not only the leaf path.
- The manifest path and generated document path must not be symlinks.
- Different manifest entries must not resolve to the same physical source file.
- The generated document is written atomically via a temporary file in the same directory.
  Short writes are handled in a loop; `InterruptedError` is retried and zero progress is
  treated as an error. Permission bits are applied before the temporary file is fsynced.
  Interrupted or failed writes leave the destination unchanged and remove the temporary
  file. Broken symlinks are rejected as symlinks, not as missing paths.
- Existing generated document permission bits are preserved on rewrite; a new generated
  document is created with mode `0644`.
- The generator does not create missing feature or parent control directories.
- Duplicate rows in the compact `tasks.md` status table and duplicate
  `## Current status` sections are rejected.
- Any symlink object under `tasks/` is rejected, including symlink directories.
- All Markdown fragments under `tasks/` are discovered recursively; the only Markdown
  file allowed outside `manifest.txt` is the root `tasks/README.md`.
- The verifier checks the physical encounter order of task definitions `T001`–`T332`
  while reading manifest fragments.
- The verifier checks that each phase filename declares exactly one matching
  `## Phase N:` header.
- The verifier compares the compact `tasks.md` status table against checkbox state
  in phase files; it does not hardcode a fixed last-completed task ID.
- After editing any source fragment, regenerate `tasks.generated.md` and run both
  `--check` and the verifier.

## Agent reading scope

When executing a task, read only:

- [`../tasks.md`](../tasks.md) — compact index and current status
- [`conventions.md`](conventions.md) — task format and labeling rules
- The current phase file — e.g. [`phase-11-identity-use-cases.md`](phase-11-identity-use-cases.md)
- Predecessor phase files required by `(depends: ...)` on the target task
- [`dependencies.md`](dependencies.md) or [`traceability.md`](traceability.md) only when
  the task explicitly requires broader execution-order or traceability context

Do **not** load `tasks.generated.md` unless you need the entire 332-task document.

### Example: executing T083

```text
Для выполнения T083 прочитать:

- tasks.md
- tasks/conventions.md
- tasks/phase-11-identity-use-cases.md
- нужные реализации и непосредственно связанные predecessor tasks из Phase 10

Не требуется загружать tasks.generated.md.
```

## Assembly order

Source fragments are listed in [`manifest.txt`](manifest.txt). The generator concatenates
them in that exact order without normalizing line endings or text.
