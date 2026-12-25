#!/usr/bin/env python3
"""Record a verified production release in LEWO_CONFIRMED_PRODUCTION.

The release has already succeeded, so a failure here only warns and leaves the
value for a manual update. An outdated mark is safe: release_needed.py then
compares against an older revision and requires a candidate.
"""

import json
import os
from pathlib import Path
import re
import subprocess


VARIABLE = "LEWO_CONFIRMED_PRODUCTION"


def gh_api(token, *args, data=None):
    """Return the response body, or None when GitHub answers 404."""
    result = subprocess.run(
        ["gh", "api", *args], env=os.environ | {"GH_TOKEN": token},
        input=data, capture_output=True, text=True, timeout=30,
    )
    if result.returncode == 0:
        return result.stdout
    if "(HTTP 404)" in result.stderr:
        return None
    raise ValueError(" ".join(result.stderr.split()) or "GitHub API request failed")


def marked_revision(value):
    try:
        mark = json.loads(value)
        revision, fingerprint = mark["revision"], mark["public_input_sha256"]
        if re.fullmatch(r"[0-9a-f]{40}", revision) and re.fullmatch(r"[0-9a-f]{64}", fingerprint):
            return revision
    except (KeyError, TypeError, ValueError):
        pass
    return None  # An empty or damaged mark protects nothing.


def record(repo, revision, value):
    token = os.environ.get("VARIABLES_TOKEN", "")
    if not token:
        raise ValueError("No GitHub App token with Variables write")
    variables = f"repos/{repo}/actions/variables"
    # Read the live value. The vars context keeps the one from the start of the job.
    response = gh_api(token, f"{variables}/{VARIABLE}")
    current = None if response is None else json.loads(response)["value"]
    if current == value:
        return f"already points to `{revision}`"
    marked = marked_revision(current)
    if marked not in (None, revision):
        # Behind means that this run finished after a newer release was recorded.
        # A commit unknown to GitHub (404) makes the mark unusable.
        comparison = gh_api(os.environ["LEWO_TOKEN"], f"repos/{repo}/compare/{marked}...{revision}")
        if comparison is not None and json.loads(comparison)["status"] == "behind":
            return f"kept at the newer revision `{marked}`"
    target = ("POST", variables) if response is None else ("PATCH", f"{variables}/{VARIABLE}")
    if gh_api(token, "--method", *target, "--input", "-",
              data=json.dumps({"name": VARIABLE, "value": value})) is None:
        raise ValueError("GitHub did not accept the variable update (HTTP 404)")
    return f"updated to `{revision}`"


def main():
    env = os.environ
    repo, revision, fingerprint = env["GITHUB_REPOSITORY"], env["GITHUB_SHA"], env["PUBLIC_INPUT_SHA256"]
    value = json.dumps({"revision": revision, "public_input_sha256": fingerprint}, separators=(",", ":"))
    try:
        if marked_revision(value) is None:
            raise ValueError("The release has no valid revision or public input fingerprint")
        message = f"`{VARIABLE}` {record(repo, revision, value)}."
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError) as exc:
        print(f"::warning::The release succeeded, but {VARIABLE} was not updated: {exc}")
        message = (
            f"`{VARIABLE}` was not updated. Unless it already points to a newer release, set it to:\n\n"
            f"```json\n{value}\n```"
        )
    with Path(env["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as summary:
        summary.write(f"\n{message}\n")


if __name__ == "__main__":
    main()
