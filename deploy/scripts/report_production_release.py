#!/usr/bin/env python3
"""Report the v2 receiver's outcome and the timing of the two workflows."""

import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from candidate_manifest import _utc_second


BUDGET_SECONDS = 300
OUTCOMES = {"deployed", "unchanged", "superseded", "missing-candidate", "failed", "rollback"}
STAGES = (
    ("lock_requested_at", "lock_acquired_at", "lock_wait_seconds"),
    ("backup_started_at", "backup_completed_at", "backup_seconds"),
    ("pull_started_at", "pull_completed_at", "pull_seconds"),
)
CHECKS = ("root_ok_at", "live_ok_at", "ready_ok_at", "digest_verified_at")


def elapsed(start, end):
    if start is None or end is None:
        return None
    return int((_utc_second(end, "end time") - _utc_second(start, "start time")).total_seconds())


def push_time(activities, event, created_at):
    # Repository activity describes the ref update itself. Match the push payload,
    # since a later update (or a repeated transition after a force-push) can exist.
    matches = []
    for activity in activities:
        if activity.get("activity_type") in {"push", "force_push", "pr_merge", "merge_queue_merge", "branch_creation"} and all(
            activity.get(field) == event[field] for field in ("ref", "before", "after")
        ):
            at = activity.get("timestamp")
            delay = elapsed(at, created_at)
            if delay is not None and delay >= 0:
                matches.append(at)
    return matches[0] if len(matches) == 1 else None


def promotion_timing(ci, started, main_event_at):
    created = ci.get("created_at")
    rerun = ci.get("run_attempt", 1) > 1
    trigger = "rerun" if rerun else "main-push" if ci["event"] == "push" else "recovery"
    if rerun:
        origin, source = ci.get("run_started_at"), "workflow_attempt_started_at"
    elif trigger == "main-push":
        origin = main_event_at or created
        source = "repository_activity" if main_event_at else "workflow_created_at_approximation"
    else:
        origin, source = created, "recovery_workflow_created_at"
    return {
        "trigger": trigger,
        "origin_at": origin,
        "origin_source": source if origin else "unavailable",
        "ci_created_at": created,
        "ci_run_started_at": ci.get("run_started_at"),
        "main_event_intake_seconds": elapsed(main_event_at, created),
        "ci_actions_wait_seconds": None if rerun else elapsed(created, ci.get("run_started_at")),
        "promotion_started_at": started,
        "ci_created_to_promotion_seconds": None if rerun else elapsed(created, started),
    }


def server_timing(run, result, binding, expected_digest):
    outcome, route = result["outcome"], result["route"]
    if (run["id"] != binding["run_id"] or run["run_attempt"] != binding["run_attempt"]
            or result["schema_version"] != 1 or any(result[key] != value for key, value in binding.items())
            or outcome not in OUTCOMES or route not in (None, "app-only", "full")):
        raise ValueError("Receiver result has an invalid outcome or dispatch binding")
    if outcome == "deployed" and (route is None or result["digest"] != expected_digest
                                  or any(result.get(key) is None for key in CHECKS)):
        raise ValueError("Receiver deployment is missing HTTP or expected digest evidence")
    if outcome == "unchanged" and result["digest"] != expected_digest:
        raise ValueError("Receiver kept a release with an unexpected digest")

    fields = [key for start, end, _ in STAGES for key in (start, end)] + ["runner_started_at", "switched_at", *CHECKS]
    times = {key: result.get(key) for key in fields}
    for key, value in times.items():
        if value is not None:
            _utc_second(value, key)
    durations = {label: elapsed(times[start], times[end]) for start, end, label in STAGES}
    if any(value is not None and value < 0 for value in durations.values()):
        raise ValueError("Receiver stage ended before it began")
    return {
        "outcome": outcome,
        "route": route,
        "server_created_to_runner_seconds": elapsed(run.get("created_at"), times["runner_started_at"]),
        "server_ready_at": max(times["ready_ok_at"], times["digest_verified_at"]) if outcome == "deployed" else None,
        **times,
        **durations,
    }


def github_lewo(endpoint):
    return json.loads(subprocess.check_output(
        ["gh", "api", endpoint], env=os.environ | {"GH_TOKEN": os.environ["LEWO_TOKEN"]},
        stderr=subprocess.DEVNULL, timeout=15,
    ))


def write_summary(report):
    with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as summary:
        summary.write(f"\nV2 production release measurement\n\n```json\n{json.dumps(report, indent=2)}\n```\n")


def main(server_repo, server_run_id):
    env = os.environ
    run = json.load(sys.stdin)
    binding = {
        "revision": env["GITHUB_SHA"], "source_run": int(env["SOURCE_RUN"]),
        "source_attempt": int(env["SOURCE_ATTEMPT"]), "run_id": int(server_run_id), "run_attempt": 1,
    }
    attempt = int(env["GITHUB_RUN_ATTEMPT"])
    ci = {"event": env["GITHUB_EVENT_NAME"], "run_attempt": attempt}
    repo_api = f"repos/{env['GITHUB_REPOSITORY']}"
    lewo_run = f"{repo_api}/actions/runs/{env['GITHUB_RUN_ID']}"
    main_event_at = None
    try:
        ci = github_lewo(f"{lewo_run}/attempts/{attempt}")
        if ci["event"] == "push" and attempt == 1:
            event = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
            activities = github_lewo(f"{repo_api}/activity?ref=refs%2Fheads%2Fmain&per_page=100")
            main_event_at = push_time(activities, event, ci["created_at"])
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
        print("::warning::Some GitHub promotion timestamps were unavailable.")

    report = binding | promotion_timing(ci, env["PROMOTION_STARTED_AT"], main_event_at) | {
        "lewo_run_id": int(env["GITHUB_RUN_ID"]),
        "lewo_run_attempt": attempt,
        "expected_digest": env["EXPECTED_DIGEST"],
        "server_created_at": run.get("created_at"),
        "server_run_started_at": run.get("run_started_at"),
        "server_actions_wait_seconds": elapsed(run.get("created_at"), run.get("run_started_at")),
        "server_conclusion": run.get("conclusion"),
    }
    try:
        with TemporaryDirectory() as directory:
            subprocess.run(
                ["gh", "run", "download", server_run_id, "--repo", server_repo,
                 "--name", "production-release-result-1", "--dir", directory],
                check=True, capture_output=True, timeout=30,
            )
            result = json.loads((Path(directory) / "release-result.json").read_text(encoding="utf-8"))
        report.update(server_timing(run, result, binding, env["EXPECTED_DIGEST"]))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
        report.update(outcome="failed", server_evidence="unavailable or invalid", server_ready_at=None)
        write_summary(report)
        print("::error::Could not verify the v2 receiver's production release result.")
        return 1

    report["elapsed_to_ready_seconds"] = elapsed(report["origin_at"], report["server_ready_at"])
    duration = report["elapsed_to_ready_seconds"]
    report["budget_status"] = "not-applicable"
    if report["trigger"] == "main-push" and report["outcome"] == "deployed" and report["route"] == "app-only":
        report["budget_status"] = "unknown" if duration is None or duration < 0 else (
            "over-budget" if duration > BUDGET_SECONDS else "on-time"
        )
    write_summary(report)
    if run["conclusion"] != "success" or report["outcome"] not in {"deployed", "unchanged", "superseded"}:
        return 1
    if report["outcome"] != "superseded":
        # The revision and digest were checked above, so the caller may record this release.
        with Path(env["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
            output.write("confirmed=true\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
