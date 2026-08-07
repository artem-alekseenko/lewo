# LEWO agent orchestration deployment

Single-VPS, non-HA deployment: root-owned immutable Node/application release, isolated systemd workers, and a dedicated Docker Compose Temporal/PostgreSQL stack. Temporal is localhost-only and requires mTLS. The custom `agent-orchestration/temporal-server` wrapper (ClaimMapper + Authorizer) is mandatory; `noopAuthorizer` and the stock Temporal server image are forbidden. TA013.3 is deferred.

Pins are in `roles/lewo_agent_orchestration/vars/pins.yml`; Node arm64 checksum is documented there. Secrets are external/vault inputs (`lewo_tls_material`, `lewo_temporal_db_password`, provider credential files) and must never be committed. Live apply is a separate operator action; the sample inventory is documentation only.

Install collections with `ansible-galaxy collection install -r deploy/ansible/requirements.yml`, then validate using `PATH="$HOME/.local/bin:$PATH" ansible-playbook --syntax-check deploy/ansible/playbooks/agent-orchestration.yml`. Run capability tests with `python3 -m unittest deploy/ansible/roles/lewo_agent_orchestration/files/test_capability_map_validate.py`.
