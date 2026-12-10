"""Verify production image transfer and publication."""

from __future__ import annotations

import io
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import textwrap
import unittest
from pathlib import Path


PUBLISH = Path(__file__).with_name("publish-production-image.sh").resolve()
WORKFLOW = PUBLISH.parents[2] / ".github" / "workflows" / "check-image.yml"
REVISION = "a" * 40
WORKFLOW_SHA = "e" * 40
IMAGE_ID = "sha256:" + "b" * 64
MANIFEST_DIGEST = "sha256:" + "c" * 64
OTHER_ID = "sha256:" + "d" * 64
IMAGE = "ghcr.io/artem-alekseenko/lewo"
TAG = f"{IMAGE}:{REVISION}"
PIN = f"{IMAGE}@{MANIFEST_DIGEST}"
TOKEN = "fixture-credential"

DOCKER = r'''#!/usr/bin/env python3
import json
import os
from pathlib import Path
import subprocess
import sys

args = sys.argv[1:]
with Path(os.environ['DOCKER_TRACE']).open('a') as trace:
    print(json.dumps(args), file=trace)

if args[:2] == ['image', 'load']:
    assert args[2:5] == ['--platform', 'linux/amd64', '--input']
    assert Path(args[-1]).is_file()
elif args[:2] == ['image', 'inspect']:
    local = args[-1] == os.environ['LEWO_APP_IMAGE']
    if args[3] == '{{.Id}}':
        print(os.environ['LOCAL_ID' if local else 'PULLED_ID'])
    elif args[3] == '{{.Config.User}}':
        print(os.environ['LOCAL_USER' if local else 'PULLED_USER'])
    else:
        print(os.environ['LOCAL_REVISION' if local else 'PULLED_REVISION'])
elif args[0] == 'push':
    assert args[1] == os.environ['LEWO_APP_IMAGE']
    assert 'DOCKER_AUTH_CONFIG' not in os.environ
    config = Path(os.environ['DOCKER_CONFIG']) / 'config.json'
    assert json.loads(config.read_text()) == {'credHelpers': {'ghcr.io': 'lewo-ghcr'}}
    credential = subprocess.check_output(['docker-credential-lewo-ghcr', 'get'], input=b'ghcr.io')
    assert json.loads(credential) == {'ServerURL': 'ghcr.io', 'Username': os.environ['GITHUB_ACTOR'],
                                      'Secret': os.environ['GHCR_TOKEN']}
    sys.exit(int(os.environ.get('PUSH_STATUS', '0')))
elif args[:3] == ['buildx', 'imagetools', 'inspect']:
    print(json.dumps({'digest': os.environ['REGISTRY_DIGEST']}))
elif args[:3] == ['pull', '--platform', 'linux/amd64']:
    assert args[-1] == os.environ['EXPECTED_PIN']
else:
    sys.exit(f'Unexpected docker command: {args}')
'''


@unittest.skipUnless(shutil.which("jq"), "publication requires jq")
class PublishProductionImageTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        fake_docker = self.root / "docker"
        fake_docker.write_text(DOCKER)
        fake_docker.chmod(0o755)
        self.output = self.root / "step-output"
        self.trace = self.root / "docker-trace"
        self.env = os.environ | {
            "PATH": f"{self.root}:{os.environ['PATH']}",
            "RUNNER_TEMP": temp.name,
            "DOCKER_TRACE": str(self.trace),
            "DOCKER_AUTH_CONFIG": "ignored-fixture-auth",
            "GHCR_TOKEN": TOKEN,
            "GITHUB_ACTOR": "ci-fixture",
            "GITHUB_SHA": REVISION,
            "GITHUB_WORKFLOW_SHA": REVISION,
            "LEWO_BUILD_SHA": REVISION,
            "GITHUB_OUTPUT": str(self.output),
            "LEWO_APP_IMAGE": TAG,
            "LEWO_SCANNED_IMAGE_ID": IMAGE_ID,
            "LOCAL_ID": IMAGE_ID,
            "LOCAL_REVISION": REVISION,
            "LOCAL_USER": "65532:65532",
            "PULLED_ID": IMAGE_ID,
            "PULLED_REVISION": REVISION,
            "PULLED_USER": "65532:65532",
            "REGISTRY_DIGEST": MANIFEST_DIGEST,
            "EXPECTED_PIN": PIN,
        }

    def publish(self, **overrides: str) -> subprocess.CompletedProcess[str]:
        result = subprocess.run(["bash", str(PUBLISH)], env=self.env | overrides,
                                capture_output=True, text=True, timeout=10)
        self.assertNotIn(TOKEN, result.stdout + result.stderr)
        self.assertFalse(list(self.root.glob("lewo-ghcr.*")))
        return result

    def test_outputs_verified_registry_reference(self) -> None:
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.read_text(), f"image_ref={PIN}\n")
        commands = [json.loads(line) for line in self.trace.read_text().splitlines()]
        self.assertEqual(commands[0], ["image", "inspect", "--format", "{{.Id}}", TAG])
        self.assertEqual(commands[1], ["push", TAG])
        self.assertIn(["pull", "--platform", "linux/amd64", PIN], commands)

    def test_refuses_to_push_if_local_tag_changed(self) -> None:
        result = self.publish(LOCAL_ID=OTHER_ID)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"local image ID {OTHER_ID} differs from scanned image ID {IMAGE_ID}", result.stderr)
        self.assertNotIn('"push"', self.trace.read_text())
        self.assertFalse(self.output.exists())

    def test_uses_build_sha_when_workflow_sha_differs(self) -> None:
        result = self.publish(GITHUB_SHA=WORKFLOW_SHA, GITHUB_WORKFLOW_SHA=WORKFLOW_SHA)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.read_text(), f"image_ref={PIN}\n")
        self.assertIn(json.dumps(["push", TAG]), self.trace.read_text().splitlines())

    def load_image(self, manifest: list[dict], **overrides: str) -> subprocess.CompletedProcess[str]:
        transfer = self.root / "production-image-transfer"
        transfer.mkdir(exist_ok=True)
        with tarfile.open(transfer / "production-image-1.tar", "w") as archive:
            payload = json.dumps(manifest).encode()
            entry = tarfile.TarInfo("manifest.json")
            entry.size = len(payload)
            archive.addfile(entry, io.BytesIO(payload))
        workflow = WORKFLOW.read_text()
        step = workflow.split("      - name: Verify and load the production image\n", 1)[1]
        run = step.split("        run: |\n", 1)[1].split("\n      - name:", 1)[0]
        return subprocess.run(
            ["bash", "-e", "-o", "pipefail", "-c", textwrap.dedent(run)],
            env=self.env | {"EXPECTED_IMAGE_ID": IMAGE_ID, "GITHUB_ENV": str(self.output)} | overrides,
            capture_output=True, text=True, timeout=10,
        )

    def test_transfer_accepts_one_image_with_the_expected_id(self) -> None:
        result = self.load_image([{"RepoTags": [TAG]}])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.read_text(), f"LEWO_APP_IMAGE={TAG}\n")

    def test_transfer_rejects_multiple_images_before_loading(self) -> None:
        result = self.load_image([{"RepoTags": [TAG]}, {"RepoTags": ["other:local"]}])
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.trace.exists())
        self.assertFalse(self.output.exists())

    def test_transfer_rejects_image_metadata_mismatches_before_scanning(self) -> None:
        for overrides, error in (
            ({"LOCAL_ID": OTHER_ID}, "differs from the build image ID"),
            ({"LOCAL_REVISION": WORKFLOW_SHA}, "differs from the build SHA"),
            ({"LOCAL_USER": "0:0"}, "must run as 65532:65532"),
        ):
            with self.subTest(overrides=overrides):
                result = self.load_image([{"RepoTags": [TAG]}], **overrides)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(error, result.stderr)
                self.assertFalse(self.output.exists())

    def test_failed_publish_and_registry_checks_produce_no_candidate(self) -> None:
        scenarios = (
            ({"PUSH_STATUS": "1"}, ""),
            ({"REGISTRY_DIGEST": "invalid"}, ""),
            ({"PULLED_ID": OTHER_ID}, f"registry image ID {OTHER_ID} differs from scanned image ID {IMAGE_ID}"),
            (
                {"GITHUB_SHA": WORKFLOW_SHA, "GITHUB_WORKFLOW_SHA": WORKFLOW_SHA, "PULLED_REVISION": WORKFLOW_SHA},
                "differs from build SHA",
            ),
            ({"PULLED_USER": "0:0"}, "differs from 65532:65532"),
        )
        for overrides, error in scenarios:
            with self.subTest(overrides=overrides):
                result = self.publish(**overrides)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(error, result.stderr)
                self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
