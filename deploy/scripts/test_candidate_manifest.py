"""Offline contract tests for Lewo production candidate evidence."""

from datetime import datetime
import json
import os
from pathlib import Path
import unittest
from unittest.mock import patch

from candidate_evidence import fingerprint as builder_fingerprint
from candidate_manifest import CandidateManifest, public_input_fingerprint


FIXTURES = Path(__file__).with_name("fixtures") / "candidate-manifest-v2"
VERIFICATION_TIME = datetime.fromisoformat("2026-12-04T10:00:00+00:00")


def read_json(name):
    return json.loads((FIXTURES / name).read_bytes())


class CandidateManifestTests(unittest.TestCase):
    def setUp(self):
        self.payload = (FIXTURES / "manifest.json").read_bytes()
        self.inputs = read_json("public-inputs.json")
        self.rejections = read_json("rejections.json")
        self.sbom = (FIXTURES / "application-image.cdx.json").read_bytes()

    def fingerprint(self, build_args, **versions):
        return public_input_fingerprint(
            build_args,
            **({key: self.inputs[key] for key in ("buildx_version", "buildkit_version")} | versions),
        )

    def test_round_trip_production_manifest(self):
        manifest = CandidateManifest.from_json(self.payload)
        serialized = manifest.to_json()
        self.assertEqual(json.loads(serialized), json.loads(self.payload))
        self.assertEqual(CandidateManifest.from_json(serialized), manifest)
        self.assertEqual(len({manifest.build_sha, manifest.build_tree, manifest.workflow_sha}), 3)
        self.assertNotEqual(manifest.local_config_id, manifest.registry_manifest_digest)
        manifest.verify(
            now=VERIFICATION_TIME,
            public_input_sha256=self.fingerprint(self.inputs["build_args"]),
            sbom=self.sbom,
        )

    def test_rejects_malformed_hashes(self):
        data = json.loads(self.payload)
        for field, value in self.rejections["malformed_hashes"].items():
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, f"invalid {field}"):
                CandidateManifest.from_json(json.dumps(data | {field: value}))

    def test_rejects_expired_scan_at_deadline(self):
        manifest = CandidateManifest.from_json(self.payload)
        now = datetime.fromisoformat(self.rejections["expired_at"].replace("Z", "+00:00"))
        with self.assertRaisesRegex(ValueError, "scan has expired"):
            manifest.verify(now=now, public_input_sha256=manifest.public_input_sha256, sbom=self.sbom)

    def test_rejects_changed_firebase_input(self):
        manifest = CandidateManifest.from_json(self.payload)
        changed = self.inputs["build_args"] | self.rejections["changed_build_args"]
        with self.assertRaisesRegex(ValueError, "public input fingerprint mismatch"):
            manifest.verify(now=VERIFICATION_TIME, public_input_sha256=self.fingerprint(changed), sbom=self.sbom)

    def test_fingerprint_normalizes_empty_origin_and_ignores_unlisted_environment(self):
        args = dict(reversed(list(self.inputs["build_args"].items())))
        expected = CandidateManifest.from_json(self.payload).public_input_sha256
        self.assertEqual(self.fingerprint(args), expected)
        del args["VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT"]
        self.assertEqual(self.fingerprint(args | {"GHCR_TOKEN": "fixture-only"}), expected)
        self.assertEqual(self.fingerprint(args | {"VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT": None}), expected)
        self.assertNotEqual(self.fingerprint(args, buildkit_version="v0.26.3"), expected)
        with self.assertRaisesRegex(ValueError, "empty VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT"):
            self.fingerprint(args | {"VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT": "lewo-test"})
        with self.assertRaisesRegex(ValueError, "invalid VITE_FIREBASE_APP_ID"):
            self.fingerprint(args | {"VITE_FIREBASE_APP_ID": ""})

    def test_builder_fingerprint_accepts_both_buildkit_version_labels(self):
        expected = CandidateManifest.from_json(self.payload).public_input_sha256
        for label in ("BuildKit", "BuildKit version"):
            inspection = f"Endpoint: default\n{label}: {self.inputs['buildkit_version']}\nPlatforms: linux/amd64\n"
            with (self.subTest(label=label), patch.dict(os.environ, self.inputs["build_args"], clear=True),
                  patch("candidate_evidence.command", side_effect=[self.inputs["buildx_version"], inspection]),
                  patch("builtins.print") as output):
                builder_fingerprint()
                output.assert_called_once_with(expected)

    def test_rejects_different_sbom_bytes(self):
        manifest = CandidateManifest.from_json(self.payload)
        with self.assertRaisesRegex(ValueError, "SBOM checksum mismatch"):
            manifest.verify(
                now=VERIFICATION_TIME, public_input_sha256=manifest.public_input_sha256, sbom=self.sbom + b"\n"
            )

    def test_recovery_requires_all_pr_fields_to_be_null(self):
        data = json.loads(self.payload)
        recovery = data | {"pr_number": None, "head_sha": None, "base_sha": None}
        self.assertEqual(json.loads(CandidateManifest.from_json(json.dumps(recovery)).to_json()), recovery)
        with self.assertRaisesRegex(ValueError, "null PR metadata"):
            CandidateManifest.from_json(json.dumps(data | {"pr_number": None}))

    def test_rejects_unsupported_version_and_duplicate_fields(self):
        data = json.loads(self.payload)
        with self.assertRaisesRegex(ValueError, "unsupported candidate manifest schema_version"):
            CandidateManifest.from_json(json.dumps(data | {"schema_version": 1}))
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            CandidateManifest.from_json(self.payload.replace(b"{", b'{"schema_version": 1,', 1))


if __name__ == "__main__":
    unittest.main()
