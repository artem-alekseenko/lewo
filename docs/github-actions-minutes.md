# GitHub Actions minutes

`lewo` is a private repository on the GitHub Free plan: 2,000 Linux minutes
a month are included, after which each minute costs $0.006. GitHub bills
every job separately and rounds each one up to a whole minute.

## Where minutes went in December 2026

| Day | Minutes | Cause |
|---|---|---|
| Dec 5 | ~1,140 | Full Rust/web (30–40 min) and quickstart (15–25 min) suites ran on both `push` and `pull_request` for the same commit, older runs were not cancelled, and the release flow was debugged with repeated pushes. |
| Dec 10 | ~600 | Five manual full CI runs (238 min) and thirteen `Prepare production candidate` dispatches (137 min) while the release flow was being fixed. |

An ordinary day costs 6–10 minutes, mostly the scheduled Ansible drift check
in `config-cherryserver`.

## How `ci.yml` saves minutes

- Branch work runs once through `pull_request`. `push` runs only for `main`
  and tags.
- A newer run for the same pull request or branch cancels the older one.
  Runs for `main` are never cancelled, because they promote and deploy.
- Pull requests that change only `docs/` or Markdown skip CI.
  `deploy/SECURITY_SCAN_POLICY.md` still triggers it, because the image
  checks read it. The repository secret scan runs again when the next
  production candidate is built.
- Documentation-only pull requests also skip the production candidate build,
  and merging them skips the deployment. This applies when everything merged
  since the last confirmed release is documentation too. See the
  [production release runbook](../deploy/ansible/production-image-release.md#отметка-о-подтверждённой-выкладке).
- The full Rust and quickstart suites run only on manual dispatch and
  restore Rust dependencies from `Swatinem/rust-cache`.

A branch without a pull request gets no automatic CI. Open a pull request or
dispatch CI on the branch.

## Working rules

1. Run the checks locally before you push or dispatch. Do not debug a
   workflow by pushing again and again or by repeated dispatches.
2. Dispatch the full suites once per release candidate, on the final commit.
3. Dispatch `Prepare production candidate` only after the PR checks pass.
   Each run builds the production image (about 10 minutes).
4. Before a heavy day, look at the usage page
   (Settings → Billing → Usage, grouped by repository) and set a budget with
   alerts at 75, 90 and 100 percent (Settings → Billing → Budgets and alerts).

## Optional: a self-hosted runner

Minutes on a self-hosted runner are free. A runner on your own workstation
can take the heavy manual suites. Do not run it on the production server.

1. Repository → Settings → Actions → Runners → New self-hosted runner →
   Linux x64. Follow the download and `./config.sh` steps shown there, and
   add the label `lewo-heavy`.
2. Start it with `./run.sh`, or install it as a service with
   `sudo ./svc.sh install && sudo ./svc.sh start`.
3. The machine needs Docker, a C toolchain and about 40 GB of free disk.
   The workflow installs the Rust and Node versions it pins.
4. To move a job onto it, change that job's `runs-on` to
   `[self-hosted, lewo-heavy]`. Jobs stay queued while the runner is offline.

Only use a self-hosted runner for this private repository. Pull requests from
forks must never reach it.
