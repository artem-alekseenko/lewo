"""Verify archive identity without Docker or a scanner."""

import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest

if __package__:
    from .image_archive_test_fixtures import (
        CONFIG, CONFIG_NAME, CONFIG_SECRET, OTHER_CONFIG, VALID_ID,
        write_image_archive, write_tar,
    )
else:
    from image_archive_test_fixtures import (
        CONFIG, CONFIG_NAME, CONFIG_SECRET, OTHER_CONFIG, VALID_ID,
        write_image_archive, write_tar,
    )

SCRIPT = Path(__file__).with_name("verify-image-archive.py")


class ImageArchiveIdentityTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.archive = Path(temp.name) / "image.tar"

    def verify(self, expected=VALID_ID):
        result = subprocess.run(
            ["python3", str(SCRIPT), str(self.archive), expected],
            capture_output=True, text=True,
        )
        self.assertNotIn(CONFIG_SECRET, result.stdout + result.stderr)
        return result

    def assert_rejected(self, expected=VALID_ID):
        result = self.verify(expected)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("image archive identity FAIL:", result.stderr)

    def test_accepts_matching_blob_and_legacy_config_names(self):
        for name in (CONFIG_NAME, VALID_ID.removeprefix("sha256:") + ".json"):
            with self.subTest(name=name):
                write_image_archive(self.archive, config_name=name)
                self.assertEqual(self.verify().returncode, 0)

    def test_rejects_different_config_bytes(self):
        write_image_archive(self.archive, OTHER_CONFIG)
        self.assert_rejected()

    def test_rejects_missing_malformed_and_ambiguous_manifest(self):
        valid = json.dumps([{"Config": CONFIG_NAME}]).encode()
        for manifest in (None, b"{invalid", b"[]", b"{}", b"[{}, {}]",
                         b'[{"Config":"a","Config":"b"}]', b"[null]", b"[{}]"):
            with self.subTest(manifest=manifest):
                entries = [(CONFIG_NAME, CONFIG)]
                if manifest is not None:
                    entries.append(("manifest.json", manifest))
                write_tar(self.archive, entries)
                self.assert_rejected()
        for name in ("manifest.json", "./manifest.json"):
            with self.subTest(duplicate=name):
                write_tar(self.archive, [
                    ("manifest.json", valid), (name, valid), (CONFIG_NAME, CONFIG),
                ])
                self.assert_rejected()

    def test_rejects_missing_duplicate_and_nonregular_config_members(self):
        manifest = json.dumps([{"Config": CONFIG_NAME}]).encode()
        for entries in ([], [(CONFIG_NAME, CONFIG), (CONFIG_NAME, OTHER_CONFIG)],
                        [(CONFIG_NAME, CONFIG), ("./" + CONFIG_NAME, OTHER_CONFIG)]):
            with self.subTest(entries=len(entries)):
                write_tar(self.archive, [("manifest.json", manifest), *entries])
                self.assert_rejected()
        write_tar(self.archive, [("manifest.json", manifest)])
        with tarfile.open(self.archive, "a") as archive:
            member = tarfile.TarInfo(CONFIG_NAME)
            member.type = tarfile.SYMTYPE
            member.linkname = "elsewhere"
            archive.addfile(member)
        self.assert_rejected()

    def test_rejects_malformed_config_even_if_its_hash_matches(self):
        for config in (b"not-json", b"[]", b'{"a":1,"a":2}', b'{"a":NaN}',
                       b'{"secret":"' + CONFIG_SECRET.encode() + b'"'):
            with self.subTest(config=config):
                write_image_archive(self.archive, config)
                self.assert_rejected("sha256:" + hashlib.sha256(config).hexdigest())

    def test_rejects_invalid_archive_and_expected_id(self):
        self.archive.write_bytes(b"not a tar")
        self.assert_rejected()
        write_image_archive(self.archive)
        self.assert_rejected("sha256:abcd")


if __name__ == "__main__":
    unittest.main()
