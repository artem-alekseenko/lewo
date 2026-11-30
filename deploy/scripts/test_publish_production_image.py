"""Verify the production publisher's registry and credential contracts."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


PUBLISH = Path(__file__).with_name("publish-production-image.sh").resolve()
REVISION = "a" * 40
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

if args[:2] == ['image', 'inspect']:
    local = args[-1] == os.environ['LEWO_APP_IMAGE']
    if args[3] == '{{.Id}}':
        print(os.environ['LOCAL_ID' if local else 'PULLED_ID'])
    elif args[3] == '{{.Config.User}}':
        print(os.environ['PULLED_USER'])
    else:
        print(os.environ['PULLED_REVISION'])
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
            "GITHUB_OUTPUT": str(self.output),
            "LEWO_APP_IMAGE": TAG,
            "LEWO_SCANNED_IMAGE_ID": IMAGE_ID,
            "LOCAL_ID": IMAGE_ID,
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

    def test_failed_publish_and_registry_checks_produce_no_candidate(self) -> None:
        scenarios = (
            ({"PUSH_STATUS": "1"}, ""),
            ({"REGISTRY_DIGEST": "invalid"}, ""),
            ({"PULLED_ID": OTHER_ID}, f"registry image ID {OTHER_ID} differs from scanned image ID {IMAGE_ID}"),
            ({"PULLED_REVISION": "e" * 40}, "differs from event SHA"),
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
