#!/usr/bin/env python3
"""Resolve and verify one production candidate for an immutable main destination."""

import argparse
from datetime import datetime, timezone
import hashlib
from io import BytesIO
import json
from pathlib import Path
import re
import subprocess
from zipfile import BadZipFile, ZipFile

from candidate_evidence import policy_fingerprint
from candidate_manifest import CandidateManifest, _match, _positive_id, _utc_second
from candidate_readiness import CONTEXT, GITHUB_REPO_URL, REPOSITORY, WORKFLOW
from resolve_candidate_source import _fetch_commit, _github_api, _github_bytes, _main_tip, _oid, _read_commit


REPO_API = f"repos/{REPOSITORY}"
PUBLISH_JOB = "Build and publish verified candidate / Build and check image"
REQUIRED_JOBS = (
    "resolve",
    "Check candidate dependencies",
    "Build and publish verified candidate / Build production image",
    PUBLISH_JOB,
)
EVIDENCE_FILES = {"manifest.json": 64 * 1024, "application-image.cdx.json": 16 * 1024 * 1024}


def _items(endpoint, key=None):
    pages = json.loads(_github_bytes(f"{REPO_API}/{endpoint}?per_page=100", "--paginate", "--slurp"))
    if not isinstance(pages, list) or not pages:
        raise ValueError("Missing GitHub API page")
    for page in pages:
        items = page if key is None else page[key]
        if not isinstance(items, list) or any(not isinstance(item, dict) for item in items):
            raise ValueError("Invalid GitHub API page")
        yield from items


def _merged_pr(destination):
    numbers = {pr["number"] for pr in _items(f"commits/{destination}/pulls")}
    merged = []
    for number in sorted(numbers):
        _positive_id(number, "PR number")
        pr = _github_api(f"{REPO_API}/pulls/{number}")
        if (pr["number"] == number and pr["merged"] is True and pr["state"] == "closed"
                and pr["merge_commit_sha"] == destination and pr["base"]["ref"] == "main"
                and pr["base"]["repo"]["full_name"] == REPOSITORY
                and (pr["head"]["repo"] or {}).get("full_name") == REPOSITORY):
            merged.append((number, _oid(pr["head"]["sha"], "merged PR head")))
    if len(merged) != 1:
        raise ValueError("Expected one merged same-repository PR for the destination")
    return merged[0]


def _readiness_pointer(head):
    # GitHub lists statuses newest first. A pending refresh supersedes old success.
    status = next((item for item in _items(f"commits/{head}/statuses") if item["context"] == CONTEXT), None)
    if status is None or status["state"] != "success":
        raise ValueError("Missing successful readiness status for the merged PR head")
    link = re.fullmatch(
        rf"{re.escape(GITHUB_REPO_URL)}/actions/runs/([1-9][0-9]{{0,15}})/attempts/([1-9][0-9]{{0,15}})",
        status["target_url"] or "",
    )
    if link is None:
        raise ValueError("Readiness status does not identify a candidate attempt")
    return int(link[1]), int(link[2])


def _successful_run(endpoint, run_id, attempt):
    run = _github_api(f"{REPO_API}/{endpoint}")
    if (run["id"] != run_id or run["run_attempt"] != attempt
            or run["status"] != "completed" or run["conclusion"] != "success"
            or run["event"] != "workflow_dispatch" or run["head_branch"] != "main"
            or run["repository"]["full_name"] != REPOSITORY
            or run["head_repository"]["full_name"] != REPOSITORY
            or run["path"] not in (f".github/workflows/{WORKFLOW}", f".github/workflows/{WORKFLOW}@main")):
        raise ValueError("Expected a successful attempt of the trusted main candidate workflow")
    return run


def _verify_jobs(attempt_endpoint, run):
    jobs = list(_items(f"{attempt_endpoint}/jobs", "jobs"))
    for name in REQUIRED_JOBS:
        matches = [job for job in jobs if job["name"] == name]
        if len(matches) != 1 or any(
            job["status"] != "completed" or job["conclusion"] != "success"
            or job["run_id"] != run["id"] or job["head_sha"] != run["head_sha"]
            for job in matches
        ):
            raise ValueError(f"Missing successful candidate job: {name}")
    publish = next(job for job in jobs if job["name"] == PUBLISH_JOB)
    uploads = [step for step in publish["steps"] if step["name"] == "Upload promotable candidate evidence"]
    if len(uploads) != 1 or uploads[0]["status"] != "completed" or uploads[0]["conclusion"] != "success":
        raise ValueError("Missing successful candidate evidence upload")
    return uploads[0]


def _evidence(run_endpoint, run, upload):
    name = f"production-candidate-{run['run_attempt']}"
    matches = [item for item in _items(f"{run_endpoint}/artifacts", "artifacts") if item["name"] == name]
    if len(matches) != 1 or matches[0]["expired"] is not False:
        raise ValueError("Missing unique unexpired candidate evidence artifact")
    artifact = matches[0]
    size = artifact["size_in_bytes"]
    if type(size) is not int or not 0 < size <= sum(EVIDENCE_FILES.values()) + 64 * 1024:
        raise ValueError("Invalid candidate evidence archive size")
    binding = artifact["workflow_run"]
    if (binding["id"] != run["id"] or binding["head_branch"] != "main"
            or binding["head_sha"] != run["head_sha"]
            or binding["repository_id"] != run["repository"]["id"]
            or binding["head_repository_id"] != run["head_repository"]["id"]):
        raise ValueError("Evidence artifact does not belong to the trusted run")
    created = _utc_second(artifact["created_at"], "artifact creation time")
    if not (_utc_second(upload["started_at"], "evidence upload start") <= created
            <= _utc_second(upload["completed_at"], "evidence upload completion")):
        raise ValueError("Evidence artifact was not created during the attempt's upload step")

    artifact_id = artifact["id"]
    _positive_id(artifact_id, "artifact ID")
    archive = _github_bytes(f"{REPO_API}/actions/artifacts/{artifact_id}/zip")
    if artifact["digest"] != f"sha256:{hashlib.sha256(archive).hexdigest()}":
        raise ValueError("Candidate evidence archive digest mismatch")
    with ZipFile(BytesIO(archive)) as evidence:
        if sorted(evidence.namelist()) != sorted(EVIDENCE_FILES) or any(
            evidence.getinfo(file).file_size > limit for file, limit in EVIDENCE_FILES.items()
        ):
            raise ValueError("Unexpected candidate evidence files or sizes")
        return (CandidateManifest.from_json(evidence.read("manifest.json")),
                evidence.read("application-image.cdx.json"))


def _verify_git(repo, manifest, destination, pr_number, head):
    destination_tree, _ = _read_commit(repo, destination)
    if (manifest.pr_number, manifest.head_sha) != (pr_number, head):
        raise ValueError("Candidate does not match the merged PR and its final head")
    if manifest.build_tree != destination_tree:
        raise ValueError("Candidate tree does not match the full destination tree")
    if pr_number is None:
        if manifest.build_sha != destination:
            raise ValueError("Recovery candidate must bind the exact destination commit")
    else:
        tree, parents = _fetch_commit(repo, manifest.build_sha)
        if (tree != destination_tree or manifest.base_sha != manifest.workflow_sha
                or parents != [manifest.base_sha.encode("ascii"), head.encode("ascii")]):
            raise ValueError("Candidate Git commit, tree or synthetic merge parents do not match")

    if manifest.workflow_sha != destination:
        _fetch_commit(repo, manifest.workflow_sha)
    if any(manifest.policy_sha256 != policy_fingerprint(repo, sha)
           for sha in (manifest.workflow_sha, destination)):
        raise ValueError("Candidate release policy fingerprint mismatch")


def _verify_registry(manifest):
    # Query registry metadata by digest. Docker checks the referenced manifest
    # and reports its config descriptor without downloading application layers.
    ref = f"ghcr.io/{REPOSITORY}@{manifest.registry_manifest_digest}"
    remote = json.loads(subprocess.check_output(
        ["docker", "manifest", "inspect", "--verbose", ref], stderr=subprocess.PIPE, timeout=30,
    ))
    descriptor = remote["Descriptor"]
    image = remote.get("OCIManifest") or remote["SchemaV2Manifest"]
    platform = descriptor["platform"]
    if (descriptor["digest"] != manifest.registry_manifest_digest
            or image["config"]["digest"] != manifest.local_config_id
            or f"{platform['os']}/{platform['architecture']}" != manifest.platform):
        raise ValueError("Registry digest, image config digest or platform mismatch")


def verify_candidate(repo, destination, public_input_sha256, *, recovery=None, now=None):
    """Return immutable promotion inputs; the caller supplies a trusted fingerprint."""
    _oid(destination, "destination")
    _match(public_input_sha256, r"[0-9a-f]{64}", "current public input fingerprint")
    if recovery is None:
        pr_number, head = _merged_pr(destination)
        run_id, attempt = _readiness_pointer(head)
    else:
        pr_number = head = None
        run_id, attempt = recovery
    _positive_id(run_id, "run ID")
    _positive_id(attempt, "run attempt")

    run_endpoint = f"actions/runs/{run_id}"
    attempt_endpoint = f"{run_endpoint}/attempts/{attempt}"
    run = _successful_run(attempt_endpoint, run_id, attempt)
    upload = _verify_jobs(attempt_endpoint, run)
    manifest, sbom = _evidence(run_endpoint, run, upload)
    if (manifest.repository, manifest.run_id, manifest.run_attempt, manifest.workflow_sha) != (
        REPOSITORY, run_id, attempt, run["head_sha"],
    ):
        raise ValueError("Candidate manifest does not bind the trusted workflow attempt")
    _verify_git(repo, manifest, destination, pr_number, head)
    manifest.verify(now=now or datetime.now(timezone.utc), public_input_sha256=public_input_sha256, sbom=sbom)
    _verify_registry(manifest)
    current_run = _successful_run(run_endpoint, run_id, attempt)
    if current_run["head_sha"] != manifest.workflow_sha:
        raise ValueError("Candidate attempt was superseded")
    if recovery is not None and _main_tip(REPOSITORY) != destination:
        raise ValueError("Recovery destination is no longer the main tip")

    return {
        "destination_sha": destination,
        "run_id": run_id,
        "run_attempt": attempt,
        "registry_manifest_digest": manifest.registry_manifest_digest,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path.cwd())
    parser.add_argument("--destination", required=True)
    parser.add_argument("--public-input-sha256", required=True)
    parser.add_argument("--run-id", type=int, help="Exact-main recovery run ID")
    parser.add_argument("--run-attempt", type=int, help="Exact-main recovery attempt")
    args = parser.parse_args()
    if (args.run_id is None) != (args.run_attempt is None):
        parser.error("Recovery requires both --run-id and --run-attempt")
    recovery = None if args.run_id is None else (args.run_id, args.run_attempt)
    try:
        result = verify_candidate(args.repo, args.destination, args.public_input_sha256, recovery=recovery)
    except (KeyError, TypeError, BadZipFile, RuntimeError, UnicodeError):
        parser.exit(1, "Production candidate: Invalid or incomplete verification evidence\n")
    except (OSError, subprocess.SubprocessError):
        parser.exit(1, "Production candidate: Could not read Git or registry evidence\n")
    except ValueError as exc:
        parser.exit(1, f"Production candidate: {exc}\n")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
