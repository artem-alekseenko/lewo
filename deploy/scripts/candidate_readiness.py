#!/usr/bin/env python3
"""Request and report production candidates using GitHub and Git metadata."""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import sleep

from candidate_manifest import CandidateManifest, _positive_id
from release_needed import release_needed
from resolve_candidate_source import (
    MergePendingError, _github_api, _main_tip, _oid, _pull_snapshot, resolve_source,
)


REPOSITORY = "artem-alekseenko/lewo"
WORKFLOW = "production-candidate.yml"
CONTEXT = "production-candidate/readiness"
GITHUB_REPO_URL = f"https://github.com/{REPOSITORY}"


def _run_url(run_id, attempt):
    return f"{GITHUB_REPO_URL}/actions/runs/{run_id}/attempts/{attempt}"


def _post_status(head, state, description, url):
    subprocess.run(
        ["gh", "api", "--hostname", "github.com", "--method", "POST",
         f"repos/{REPOSITORY}/statuses/{head}", "-f", f"context={CONTEXT}",
         "-f", f"state={state}", "-f", f"description={description}", "-f", f"target_url={url}"],
        check=True, timeout=30, stdout=subprocess.DEVNULL,
    )


def _dispatch(number, head):
    # A run started with the workflow's own token never emits workflow_run, so the
    # readiness report would never fire. Dispatch with the GitHub App token instead.
    token = os.environ.get("DISPATCH_TOKEN", "")
    if not token:
        raise ValueError("Set DISPATCH_TOKEN to a GitHub App token with Actions write on the repository")
    subprocess.run(
        ["gh", "workflow", "run", WORKFLOW, "--repo", f"github.com/{REPOSITORY}",
         "--ref", "main", "-f", f"pr_number={number}", "-f", f"expected_head={head}"],
        check=True, timeout=30, env=os.environ | {"GH_TOKEN": token},
    )


def _request_identity(event_name, event):
    if event_name == "workflow_dispatch":
        inputs = event["inputs"]
        number = inputs["pr_number"]
        if not re.fullmatch(r"[1-9][0-9]{0,15}", number):
            raise ValueError("Expected a positive PR number")
        number, head = int(number), inputs["expected_head"]
    elif event_name == "pull_request_target":
        pr = event["pull_request"]
        if (
            (pr["head"]["repo"] or {}).get("full_name") != REPOSITORY
            or pr["base"]["repo"]["full_name"] != REPOSITORY
            or pr["base"]["ref"] != "main"
        ):
            return None
        number, head = pr["number"], pr["head"]["sha"]
    else:
        raise ValueError("Unexpected candidate request event")
    _positive_id(number, "PR number")
    return number, _oid(head, "PR head")


def _resolve_request(number, head):
    # The first PR API request starts computing the merge after a synchronize.
    for _ in range(10):
        try:
            return resolve_source(Path.cwd(), REPOSITORY, pr_number=number, expected_head=head)
        except MergePendingError:
            sleep(2)
    return resolve_source(Path.cwd(), REPOSITORY, pr_number=number, expected_head=head)


def _confirmed_fingerprint():
    try:
        confirmed = json.loads(os.environ.get("CONFIRMED_PRODUCTION", ""))
        revision, deployed = confirmed["revision"], confirmed["public_input_sha256"]
        if not re.fullmatch(r"[0-9a-f]{40}", revision) or not re.fullmatch(r"[0-9a-f]{64}", deployed):
            return None, None, None
        # Use the configured versions, as CI does on main. The builder on this machine
        # is not the one that builds candidates, so its versions prove nothing.
        current = subprocess.check_output(
            [sys.executable, str(Path(__file__).with_name("candidate_evidence.py")), "fingerprint-configured"],
            text=True, stderr=subprocess.PIPE, timeout=45,
        ).strip()
        return revision, deployed, current
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError):
        # Without confirmed, comparable inputs, require a candidate.
        return None, None, None


def request(event_name, event, url):
    identity = _request_identity(event_name, event)
    if identity is None:
        return
    number, head = identity
    source = _resolve_request(number, head)
    revision, deployed, current = _confirmed_fingerprint()
    needs_release = release_needed(
        Path.cwd(), target_revision=source["build_sha"], deployed_revision=revision,
        deployed_public_input_sha256=deployed, current_public_input_sha256=current,
    )
    if (
        _pull_snapshot(REPOSITORY, number, head) != (source["base_sha"], source["build_sha"])
        or _main_tip(REPOSITORY) != source["base_sha"]
    ):
        raise ValueError("PR base or merge changed before the candidate request")
    if needs_release:
        _post_status(head, "pending", "Preparing production candidate", url)
        try:
            _dispatch(number, head)
        except (OSError, ValueError, subprocess.SubprocessError):
            _post_status(head, "failure", "Could not request a production candidate", url)
            raise
    else:
        _post_status(head, "success", f"No production release needed (tree {source['build_tree']})", url)


def _load_manifest(run_id, attempt):
    # The caller has identified a successful run of the trusted main workflow.
    with TemporaryDirectory() as root:
        subprocess.run(
            ["gh", "run", "download", str(run_id), "--repo", f"github.com/{REPOSITORY}",
             "--name", f"production-candidate-{attempt}", "--dir", root],
            check=True, timeout=60,
        )
        return CandidateManifest.from_json((Path(root) / "manifest.json").read_bytes())


def ready(event, now):
    completed = event["workflow_run"]
    run_id, attempt = completed["id"], completed["run_attempt"]
    _positive_id(run_id, "run ID")
    _positive_id(attempt, "run attempt")
    run = _github_api(f"repos/{REPOSITORY}/actions/runs/{run_id}")
    # The current run record also rules out a superseded completion event after a rerun.
    if (
        run["id"] != run_id or run["run_attempt"] != attempt
        or run["status"] != "completed" or run["conclusion"] != "success"
        or run["event"] != "workflow_dispatch" or run["head_branch"] != "main"
        or run["repository"]["full_name"] != REPOSITORY
        or run["head_repository"]["full_name"] != REPOSITORY
        or run["path"] not in (f".github/workflows/{WORKFLOW}", f".github/workflows/{WORKFLOW}@main")
    ):
        raise ValueError("Expected the completed successful attempt of the main candidate workflow")

    manifest = _load_manifest(run_id, attempt)
    if (
        manifest.repository != REPOSITORY or manifest.workflow_sha != run["head_sha"]
        or manifest.run_id != run_id or manifest.run_attempt != attempt
        or not manifest.scanned_at <= now.strftime("%Y-%m-%dT%H:%M:%SZ") < manifest.expires_at
    ):
        raise ValueError("Candidate manifest does not match the successful run or is outside its validity window")
    if manifest.pr_number is None:
        return  # Exact-main recovery has no PR status.

    source = resolve_source(
        Path.cwd(), REPOSITORY, pr_number=manifest.pr_number, expected_head=manifest.head_sha,
    )
    if (
        manifest.base_sha != source["base_sha"] or manifest.build_tree != source["build_tree"]
        or manifest.workflow_sha != source["base_sha"]
    ):
        raise ValueError("Completed candidate was superseded by a different base or tree")
    _post_status(
        manifest.head_sha, "success", f"Production candidate ready (tree {manifest.build_tree})",
        _run_url(run_id, attempt),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("request", "ready"))
    args = parser.parse_args()
    try:
        if os.environ["GITHUB_REPOSITORY"] != REPOSITORY or os.environ["GITHUB_REF"] != "refs/heads/main":
            raise ValueError("Expected the trusted main workflow")
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
        event_name = os.environ["GITHUB_EVENT_NAME"]
        if args.mode == "request":
            run_id, attempt = int(os.environ["GITHUB_RUN_ID"]), int(os.environ["GITHUB_RUN_ATTEMPT"])
            request(event_name, event, _run_url(run_id, attempt))
        elif event_name == "workflow_run":
            ready(event, datetime.now(timezone.utc))
        else:
            raise ValueError("Unexpected candidate completion event")
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError) as exc:
        parser.exit(1, f"Candidate readiness: {exc}\n")


if __name__ == "__main__":
    main()
