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
        CONFIG, CONFIG_NAME, CONFIG_SECRET, OTHER_CONFIG, VALID_ID, OCIArchiveFixture,
        write_image_archive, write_tar,
    )
else:
    from image_archive_test_fixtures import (
        CONFIG, CONFIG_NAME, CONFIG_SECRET, OTHER_CONFIG, VALID_ID, OCIArchiveFixture,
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


    def oci_fixture(self, *, attestation=True):
        fixture = OCIArchiveFixture()
        selected = fixture.select()
        descriptors = [selected]
        if attestation:
            descriptors.append(fixture.attestation())
        index = fixture.index(descriptors)
        fixture.root(index)
        return fixture, index

    def test_accepts_oci_index_and_selected_manifest_and_config_identities(self):
        for attestation in (False, True):
            fixture, index = self.oci_fixture(attestation=attestation)
            fixture.write(self.archive)
            for descriptor in (index, fixture.selected, fixture.config_descriptor):
                with self.subTest(attestation=attestation, media_type=descriptor["mediaType"]):
                    result = self.verify(descriptor["digest"])
                    self.assertEqual(result.returncode, 0, result.stderr)

    def test_accepts_direct_oci_platform_manifest(self):
        fixture = OCIArchiveFixture()
        selected = fixture.select()
        del selected["platform"]
        fixture.root(selected)
        fixture.write(self.archive)
        self.assertEqual(self.verify(selected["digest"]).returncode, 0)

    def test_rejects_corrupted_referenced_index_manifest_config_and_layers(self):
        for part in ("index", "selected", "config", "layer", "attestation"):
            with self.subTest(part=part):
                fixture, index = self.oci_fixture()
                att = json.loads(fixture.entries[fixture.name(index)])["manifests"][1]
                descriptor = {
                    "index": index, "selected": fixture.selected,
                    "config": fixture.config_descriptor, "layer": fixture.layers[0],
                    "attestation": att,
                }[part]
                name = fixture.name(descriptor)
                data = fixture.entries[name]
                fixture.entries[name] = bytes([data[0] ^ 1]) + data[1:]
                fixture.write(self.archive)
                for identity in (index, fixture.config_descriptor):
                    self.assert_rejected(identity["digest"])

    def test_rejects_incorrect_descriptor_sizes(self):
        for part in ("root", "platform", "config", "layer", "attestation"):
            with self.subTest(part=part):
                fixture = OCIArchiveFixture()
                if part in ("config", "layer"):
                    descriptor = fixture.config_descriptor if part == "config" else fixture.layers[0]
                    descriptor["size"] += 1
                selected = fixture.select()
                attestation = fixture.attestation()
                if part in ("platform", "attestation"):
                    descriptor = selected if part == "platform" else attestation
                    descriptor["size"] += 1
                index = fixture.index([selected, attestation])
                if part == "root":
                    index["size"] += 1
                fixture.root(index)
                fixture.write(self.archive)
                self.assert_rejected(index["digest"])

    def test_rejects_unreachable_matching_blob_and_nonselected_attestation(self):
        fixture, index = self.oci_fixture()
        unreachable = fixture.blob(OTHER_CONFIG, "application/vnd.oci.image.config.v1+json")
        attestation = json.loads(fixture.entries[fixture.name(index)])["manifests"][1]
        fixture.write(self.archive)
        for descriptor in (unreachable, attestation):
            self.assert_rejected(descriptor["digest"])

    def test_rejects_wrong_or_ambiguous_platform_selection(self):
        for platform in (None, {}, {"os": "linux", "architecture": "arm64"},
                         {"os": "unknown", "architecture": "unknown"}):
            with self.subTest(platform=platform):
                fixture = OCIArchiveFixture()
                selected = fixture.select()
                selected["platform"] = platform
                index = fixture.index([selected])
                fixture.root(index)
                fixture.write(self.archive)
                self.assert_rejected(index["digest"])
        fixture = OCIArchiveFixture()
        selected = fixture.select()
        index = fixture.index([selected, selected.copy()])
        fixture.root(index)
        fixture.write(self.archive)
        self.assert_rejected(index["digest"])

    def test_rejects_mismatched_docker_manifest_config_and_layer_order(self):
        for part in ("Config", "Layers"):
            with self.subTest(part=part):
                fixture, index = self.oci_fixture()
                if part == "Config":
                    fixture.docker_manifest["Config"] = fixture.name(fixture.layers[0])
                else:
                    fixture.docker_manifest["Layers"].reverse()
                fixture.root(index)
                fixture.write(self.archive)
                self.assert_rejected(index["digest"])

    def test_rejects_missing_malformed_duplicate_and_unsafe_oci_metadata(self):
        for part in ("index.json", "oci-layout", "platform", "config", "layer"):
            for damage in ("missing", "malformed", "duplicate", "alias"):
                with self.subTest(part=part, damage=damage):
                    fixture, index = self.oci_fixture()
                    name = {
                        "platform": fixture.name(fixture.selected),
                        "config": fixture.name(fixture.config_descriptor),
                        "layer": fixture.name(fixture.layers[0]),
                    }.get(part, part)
                    data = fixture.entries[name]
                    if damage == "missing":
                        del fixture.entries[name]
                    elif damage == "malformed":
                        fixture.entries[name] = b'{invalid'
                    elif damage == "alias":
                        fixture.entries["./" + name] = data
                    entries = list(fixture.entries.items())
                    if damage == "duplicate":
                        entries.append((name, data))
                    write_tar(self.archive, entries)
                    self.assert_rejected(index["digest"])
                    # Even when the config digest is requested, the OCI graph must pass.
                    self.assert_rejected(fixture.config_descriptor["digest"])

    def test_rejects_hashed_duplicate_json_keys_and_malformed_descriptor_types(self):
        fixture = OCIArchiveFixture()
        selected = fixture.select()
        index = fixture.blob(
            b'{"schemaVersion":2,"schemaVersion":2,"manifests":[]}',
            "application/vnd.oci.image.index.v1+json",
        )
        fixture.root(index)
        fixture.write(self.archive)
        self.assert_rejected(index["digest"])
        for value in ([], None, True):
            with self.subTest(media_type=value):
                fixture = OCIArchiveFixture()
                selected = fixture.select()
                selected["mediaType"] = value
                index = fixture.index([selected])
                fixture.root(index)
                fixture.write(self.archive)
                self.assert_rejected(index["digest"])

    def test_rejects_hashed_malformed_config_and_platform_manifest(self):
        for part in ("config", "manifest"):
            for document in (b"[]", b'{invalid', b'{"a":1,"a":2}'):
                with self.subTest(part=part, document=document):
                    fixture = OCIArchiveFixture()
                    if part == "config":
                        config = fixture.blob(document, "application/vnd.oci.image.config.v1+json")
                        fixture.manifest["config"] = config
                        fixture.docker_manifest["Config"] = fixture.name(config)
                        selected = fixture.select()
                    else:
                        selected = fixture.blob(document, "application/vnd.oci.image.manifest.v1+json")
                        selected["platform"] = fixture.platform
                    index = fixture.index([selected])
                    fixture.root(index)
                    fixture.write(self.archive)
                    self.assert_rejected(index["digest"])

    def test_rejects_unrecognized_or_unrelated_attestation(self):
        for damage in ("marker", "reference"):
            with self.subTest(damage=damage):
                fixture = OCIArchiveFixture()
                selected = fixture.select()
                attestation = fixture.attestation()
                if damage == "marker":
                    attestation["annotations"].clear()
                else:
                    attestation["annotations"]["vnd.docker.reference.digest"] = VALID_ID
                index = fixture.index([selected, attestation])
                fixture.root(index)
                fixture.write(self.archive)
                self.assert_rejected(index["digest"])


if __name__ == "__main__":
    unittest.main()
