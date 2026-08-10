# Production deployment verification fixtures

These are committed, non-secret example renders for the Ansible example inventory.
The templates in `deploy/ansible/roles/lewo_agent_orchestration/templates/` are authoritative. Re-render fixtures after template or matrix changes; private key contents and production credentials are deliberately absent.

## Layout

| Path | Contents |
| --- | --- |
| `systemd/` | Worker units, Temporal infra, lifecycle timers (backup/retention/metrics/deadman/restore-drill) |
| `env/` | Per-role env + `lifecycle.env` (paths only; no secret values) |
| `network/` | nftables include |
| `compose/` | Temporal compose + server-config (metrics: container `0.0.0.0:8000`, Compose publishes `127.0.0.1:8000:8000` only) |
| `lifecycle/` | Backup/restore/retention/replay-gate/deploy/rollback scripts |
| `pins.json` | Immutable pins including restic `0.18.1` |

## Status

**TA013.1 / TA013.2 / TA013.3 accepted as implementation.** Live VPS apply has
not been performed. `RTO <= 4h` is a target until Temporal+mTLS recovery drill
PASSes (distinct from repository implementation acceptance).

Temporal PostgreSQL recovery = fresh database reconstruction from Model B
logical dumps (`temporal` + `temporal_visibility`). Role/password authority =
current Ansible/Vault authority, not the backup.

## Safety

- `lewo_enable_services=false` in render playbook — no workload start.
- Restore / rollback / Temporal upgrade are **not** part of ordinary convergence.
- Host-loss alerting requires an off-host dead-man observer (documented in lifecycle scripts).
