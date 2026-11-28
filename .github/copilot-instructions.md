# Commit messages

When generating a commit message, return a single plain-text header in the form `type(scope): describe the change (TASK-ID)`.

- Describe the change in the staged diff. Choose one Conventional Commits type from `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `style`, and `revert`.
- Always include a scope in parentheses after the type, including for `docs` commits. Identify the affected component with lowercase ASCII letters and digits, using single hyphens between words. When a filename is the clearest scope, use its lowercase stem (`README.md` → `readme`).
- For a breaking change, place `!` after the closing scope parenthesis.
- Write a concise imperative description in English. End the description without a period. Keep the complete header within 100 characters.
- Put one task ID in parentheses at the end when the available context identifies a task. For SpecKit, combine the specification number and task number, such as `LEWO-006-T028` for specification `006` and task `T028`. Use the existing tracker ID for external tasks, such as `PROJ-123`. Omit the suffix when the task ID cannot be established.

## Examples

- `fix(service-worker): load assets on cache miss (LEWO-006-T028)`
- `feat(auth): add authentication (PROJ-123)`
- `docs(readme): add local run instructions and prerequisites for application setup`
