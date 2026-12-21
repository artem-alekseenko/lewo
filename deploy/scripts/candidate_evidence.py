#!/usr/bin/env python3
"""Bind verified build and scan outputs to one production candidate attempt."""

import argparse
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from candidate_manifest import CandidateManifest, PLATFORM, SCAN_LIFETIME, TARGET, public_input_fingerprint


def command(*argv, cwd=None):
    return subprocess.check_output(argv, cwd=cwd, text=True).strip()


def attempt_source():
    source = json.loads(os.environ["CANDIDATE_SOURCE"])
    if source.pop("attempt") != os.environ["GITHUB_RUN_ATTEMPT"]:
        raise ValueError("Candidate source was resolved in another attempt. Re-run all jobs.")
    if source["repository"] != os.environ["GITHUB_REPOSITORY"]:
        raise ValueError("Candidate source repository does not match the current repository")
    return source


def verify_source(checkout):
    source = attempt_source()
    if command("git", "rev-parse", "HEAD", cwd=checkout) != source["build_sha"]:
        raise ValueError("Candidate checkout does not match the resolved commit")
    if command("git", "rev-parse", "HEAD^{tree}", cwd=checkout) != source["build_tree"]:
        raise ValueError("Candidate checkout does not match the resolved tree")


def fingerprint(builder="default"):
    buildx = command("docker", "buildx", "version")
    inspection = command("docker", "buildx", "inspect", "--bootstrap", builder)
    versions = re.findall(r"^[ \t]*BuildKit(?: version)?:[ \t]+(\S+)[ \t]*$", inspection, re.MULTILINE)
    if len(versions) != 1:
        raise ValueError(f"Expected one BuildKit version for builder {builder}")
    print(public_input_fingerprint(os.environ, buildx_version=buildx, buildkit_version=versions[0]))


def configured_fingerprint():
    # Promotion compares the intended versions with the versions measured by the builder.
    buildx = os.environ.get("LEWO_PROD_BUILDX_VERSION", "")
    buildkit = os.environ.get("LEWO_PROD_BUILDKIT_VERSION", "")
    if not buildx.strip() or not buildkit.strip():
        raise ValueError("Set LEWO_PROD_BUILDX_VERSION and LEWO_PROD_BUILDKIT_VERSION to the candidate builder versions")
    print(public_input_fingerprint(os.environ, buildx_version=buildx, buildkit_version=buildkit))


POLICY_PATHS = (
    ".github/workflows/production-candidate.yml", ".github/workflows/check-image.yml",
    "deploy/SECURITY_SCAN_POLICY.md", "deploy/scripts", "backend/deny.toml", "artifacts/rollout",
)


def is_test_only(path):
    # Tests and their fixtures never run while a candidate is built or promoted.
    name = path.rsplit("/", 1)[-1]
    return path.startswith("deploy/scripts/") and (
        name.startswith("test_") or name == "image_archive_test_fixtures.py"
        or path.startswith("deploy/scripts/fixtures/"))


def policy_fingerprint(checkout, revision):
    entries = command(
        "git", "--no-replace-objects", "ls-tree", "-r", "--full-tree", revision, "--", *POLICY_PATHS,
        cwd=checkout,
    ).splitlines()
    policy_entries = "\n".join(entry for entry in entries if not is_test_only(entry.split("\t", 1)[1]))
    # Hash Git blob entries so the policy identity comes from the trusted checkout.
    return hashlib.sha256(policy_entries.encode()).hexdigest()


def write_evidence(output):
    source = attempt_source()
    env = os.environ
    if command("git", "rev-parse", "HEAD") != env["WORKFLOW_SHA"]:
        raise ValueError("Evidence tooling does not match the trusted workflow revision")
    policy_sha = policy_fingerprint(Path.cwd(), env["WORKFLOW_SHA"])
    sbom = Path("artifacts/security/sbom/application-image.cdx.json").read_bytes()
    sbom_sha = hashlib.sha256(sbom).hexdigest()
    if sbom_sha != env["SBOM_SHA256"]:
        raise ValueError("Application image SBOM differs from the generated SBOM")
    image_ref = env["VERIFIED_IMAGE_REF"]
    if not image_ref.startswith("ghcr.io/artem-alekseenko/lewo@"):
        raise ValueError("Verified production image reference is required")
    scanned_at = datetime.strptime(env["SCANNED_AT"], "%Y-%m-%dT%H:%M:%SZ")
    manifest = CandidateManifest(
        **source,
        workflow_sha=env["WORKFLOW_SHA"],
        policy_sha256=policy_sha,
        run_id=int(env["GITHUB_RUN_ID"]),
        run_attempt=int(env["GITHUB_RUN_ATTEMPT"]),
        scanned_at=env["SCANNED_AT"],
        expires_at=(scanned_at + SCAN_LIFETIME).strftime("%Y-%m-%dT%H:%M:%SZ"),
        platform=PLATFORM,
        target=TARGET,
        public_input_sha256=env["PUBLIC_INPUT_SHA256"],
        local_config_id=env["LOCAL_CONFIG_ID"],
        registry_manifest_digest=image_ref.split("@", 1)[1],
        sbom_sha256=sbom_sha,
    )
    output.mkdir()
    (output / "application-image.cdx.json").write_bytes(sbom)
    (output / "manifest.json").write_text(manifest.to_json(), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    verify = modes.add_parser("verify-source")
    verify.add_argument("checkout", type=Path)
    modes.add_parser("fingerprint").add_argument("builder", nargs="?", default="default")
    modes.add_parser("fingerprint-configured")
    write = modes.add_parser("write")
    write.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        if args.mode == "verify-source":
            verify_source(args.checkout)
        elif args.mode == "fingerprint":
            fingerprint(args.builder)
        elif args.mode == "fingerprint-configured":
            configured_fingerprint()
        else:
            write_evidence(args.output)
    except (KeyError, ValueError, OSError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"Candidate evidence: {exc}\n")


if __name__ == "__main__":
    main()
