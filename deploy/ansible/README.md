# LEWO agent orchestration deployment

Single-VPS, non-HA deployment: root-owned immutable Node/application release, isolated systemd workers, and a dedicated Docker Compose Temporal/PostgreSQL stack. Temporal is localhost-only and requires mTLS. The custom `agent-orchestration/temporal-server` wrapper (ClaimMapper + Authorizer) is mandatory; `noopAuthorizer` and the stock Temporal server image are forbidden.

## TA013.3 lifecycle / recovery (accepted as implementation)

Backup is **restore durability under host loss**, not HA/failover.
TA013.3 is accepted as repository implementation. Live VPS apply and empirical
`RTO <= 4h` demonstration (Temporal+mTLS recovery drill PASS) remain separate
operator evidence.

| Concern | Mechanism |
| --- | --- |
| RPO / RTO | ≤24h / ≤4h; twice-daily restic off-host (schedule bound); monthly restore drill |
| Backup | `lewo-backup.timer` → fail-closed quiesce → Model B `pg_dump` (`temporal` + `temporal_visibility`) + `filesystem/cap/<id>/` + Git → restic |
| Restore | Explicit `playbooks/restore.yml` (never convergence); default staging; drill ≠ production |
| Retention | Temporal namespace 30d (fail-closed); local closed scopes 37d; derived SnapshotObject deletes |
| Observability | Temporal Prometheus `127.0.0.1:8000`; `lewo-metrics.timer` textfile; off-host dead-man |
| Deploy | Ansible → `deploy-release.sh` (lock + live corpus gate + atomic switch + poller health) |
| Rollback | Explicit `playbooks/rollback.yml` with fresh live corpus + health gates |
| Temporal upgrade | Explicit `playbooks/temporal-upgrade.yml`; `runtime-images.env` authority; schema before binary |

Secrets: restic repository/password and dead-man credentials are operator/Vault **files** (`RESTIC_*_FILE`, dead-man credential path). Never argv/env values. `lewo_backup_enabled=false` (default) fails closed for live backup.

Pins are in `roles/lewo_agent_orchestration/vars/pins.yml` (Node, Temporal, restic). Live apply is a separate operator action; the sample inventory is documentation only.

Install collections with `ansible-galaxy collection install -r deploy/ansible/requirements.yml`, then validate using `PATH="$HOME/.local/bin:$PATH" ansible-playbook --syntax-check deploy/ansible/playbooks/agent-orchestration.yml`. Run capability tests with `python3 -m unittest deploy/ansible/roles/lewo_agent_orchestration/files/test_capability_map_validate.py`.
