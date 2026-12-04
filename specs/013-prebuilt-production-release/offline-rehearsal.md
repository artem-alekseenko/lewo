# T012 offline release rehearsal

The Lewo checkout at T011 (`7c69fd5`) was rehearsed with the shared [manifest, SBOM, public inputs, and rejection fixtures](../../deploy/scripts/fixtures/candidate-manifest-v2/) from the [receiver handoff](server-handoff.md). The rehearsal uses local Git objects, fixture timestamps, and stubbed GitHub and registry responses.

| Scenario | Observed result |
| --- | --- |
| Valid PR candidate | The source resolver selected the synthetic merge and its tree. The producer calculated the builder fingerprint and wrote the v2 manifest and SBOM. CI verified the packaged bytes against the destination, current inputs, trusted run and attempt, and registry descriptor. The captured dispatch to `lewo-production-release.yml` on `main` sent `protocol_version` set to `2`, the destination `revision`, and the manifest's `source_run` and `source_attempt` as strings. The Lewo report accepted the matching receiver result. |
| Stale candidate | At the golden expiration instant, CI returned `missing-candidate` without emitting a dispatch tuple. The verifier fixtures also rejected stale PR head, a different attempt or tree, and mismatched workflow, inputs, registry digest, or SBOM. The dispatch fixture for a superseded main tip sent no request. |
| Docs after failed delivery | A fixture receiver first returned `failed` for the application change. With the prior confirmed revision still in effect, a child commit changing only `README.md` required release evaluation. The old candidate could not prove the new full tree. CI reported `missing-candidate` and sent no request for the docs commit. |
| Repeated promotion | Two fixture dispatches for the same destination and candidate sent identical inputs. The first receiver run reported `deployed`. A distinct receiver run reported `unchanged`. Lewo accepted both result bindings and kept the same expected digest. Receiver-side idempotence and recovery from a partially written inventory remain to be exercised on the isolated server. |

## Local checks

The affected release, scan, and CI wiring suites passed **148 tests**.

```sh
PYTHONPATH=deploy/scripts python3 -B -m unittest \
  test_candidate_manifest test_candidate_readiness test_ci_advisory_wiring \
  test_ci_image_vuln_scan_wiring test_ci_production_promotion test_ci_quickstart_filter_wiring \
  test_ci_sbom_wiring test_ci_secret_scan_wiring test_compose_build_app \
  test_dependency_advisories test_generate_sbom test_publish_production_image \
  test_record_image_digest test_release_needed test_resolve_candidate_source \
  test_secret_scan test_verify_production_candidate
```

The wider `python3 -B -m unittest discover -s deploy/scripts -p 'test_*.py'` ran 254 tests with four failures. Before the rehearsal edits it ran 251 tests with the same four failures. In `test_image_vuln_scan.py`, three cases construct test policy by replacing an empty exception list, and a fourth asserts the live policy has an empty list. The checked-in scan policy contains four reviewed entries.

All five workflow files parsed as YAML. The workflow syntax check ran `bash -n` over 49 Bash steps, with GitHub expressions replaced by a word before shell parsing. The CI wiring tests exercised workflow guards and the dispatch route.

```sh
/usr/bin/python3 - <<'PY'
from pathlib import Path
import re
import subprocess
import yaml

for workflow in sorted(Path(".github/workflows").glob("*.yml")):
    doc = yaml.load(workflow.read_text(), Loader=yaml.BaseLoader)
    assert isinstance(doc["on"], dict) and isinstance(doc["jobs"], dict), workflow
    for job in doc["jobs"].values():
        for step in job.get("steps", []):
            if "run" in step and step.get("shell", "bash").split()[0] == "bash":
                script = re.sub(r"\$\{\{.*?\}\}", "fixture", step["run"], flags=re.S)
                subprocess.run(["bash", "-n"], input=script, text=True, check=True)
PY
```

The local `docker compose build app` attempt failed because the sandbox could not write to Docker's Buildx activity directory. With a temporary Buildx directory, the Docker API socket still denied access during the build. The escalation request failed before it could start a build. The named Compose gate remains pending in the validator environment.

## Timing evidence

The on-budget fixture reached verified readiness at **300 seconds**. Delayed polling left that value unchanged. The fixture with the workflow-created time approximation reported **301 seconds** and `over-budget`. The `superseded` fixture reported no readiness timestamp.

Live measurements remain pending for the compatible receiver, including the isolated rehearsal of app-only, full-route, failure, rollback, and repeat behavior. The first three live ordinary releases, including web and backend changes, still need event-to-readiness timings and records of any 300-second budget overruns. [Measurement contract](spec.md#проверка-результата)
