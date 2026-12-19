#!/usr/bin/env python3
"""Verify the identity of a single application image saved by the trusted Docker daemon."""

import base64
import hashlib
import json
import re
import sys
import tarfile

DIGEST = re.compile(r"sha256:[0-9a-f]{64}")
OCI_INDEX = "application/vnd.oci.image.index.v1+json"
OCI_MANIFEST = "application/vnd.oci.image.manifest.v1+json"
OCI_CONFIG = "application/vnd.oci.image.config.v1+json"
OCI_LAYERS = {
    "application/vnd.oci.image.layer.v1.tar",
    "application/vnd.oci.image.layer.v1.tar+gzip",
    "application/vnd.oci.image.layer.v1.tar+zstd",
}


class ArchiveIdentityError(ValueError):
    """A safe diagnostic that never includes archive contents."""


def unique_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def invalid_constant(_value):
    raise ValueError("invalid JSON constant")


def read_json(data):
    return json.loads(data, object_pairs_hook=unique_keys, parse_constant=invalid_constant)


def safe_name(name):
    return isinstance(name, str) and not any(
        part in ("", ".", "..") for part in name.split("/")
    ) and "\\" not in name and "\x00" not in name


def digest(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


def object_json(data):
    value = read_json(data)
    if not isinstance(value, dict):
        raise ArchiveIdentityError("expected a JSON object")
    return value


def image_metadata(data, media_type):
    value = object_json(data)
    if (type(value.get("schemaVersion")) is not int or value["schemaVersion"] != 2
            or value.get("mediaType", media_type) != media_type):
        raise ArchiveIdentityError("invalid OCI image metadata")
    return value


class Archive:
    def __init__(self, archive):
        self.archive = archive
        self.members = {}
        for member in archive.getmembers():
            name = member.name
            if not safe_name(name) or name in self.members:
                raise ArchiveIdentityError("unsafe or ambiguous archive member")
            self.members[name] = member

    def member(self, name):
        if not safe_name(name):
            raise ArchiveIdentityError("unsafe archive member path")
        member = self.members.get(name)
        if member is None or member.type not in (tarfile.REGTYPE, tarfile.AREGTYPE):
            raise ArchiveIdentityError("missing or non-regular archive member")
        return member

    def read(self, name):
        with self.archive.extractfile(self.member(name)) as stream:
            return stream.read()

    def descriptor(self, descriptor, media_types, *, read=True):
        if (not isinstance(descriptor, dict)
                or not isinstance(descriptor.get("mediaType"), str)
                or descriptor["mediaType"] not in media_types
                or not isinstance(descriptor.get("digest"), str)
                or not DIGEST.fullmatch(descriptor["digest"])
                or type(descriptor.get("size")) is not int
                or descriptor["size"] < 0):
            raise ArchiveIdentityError("invalid OCI descriptor")
        name = "blobs/" + descriptor["digest"].replace(":", "/")
        member = self.member(name)
        if member.size != descriptor["size"]:
            raise ArchiveIdentityError("OCI descriptor size differs from archive member")
        if read:
            data = self.read(name)
            actual = digest(data)
        else:
            # Image layers can be large. Hash their stored bytes without extracting them.
            with self.archive.extractfile(member) as stream:
                actual = "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest()
            data = None
        if actual != descriptor["digest"]:
            raise ArchiveIdentityError("OCI descriptor digest differs from archive member")
        if "data" in descriptor:
            embedded = descriptor["data"]
            if not isinstance(embedded, str):
                raise ArchiveIdentityError("invalid embedded OCI descriptor data")
            embedded = base64.b64decode(embedded, validate=True)
            if len(embedded) != descriptor["size"] or digest(embedded) != actual:
                raise ArchiveIdentityError("embedded OCI descriptor data differs from archive member")
        return name, data


def single_index_descriptor(index):
    descriptors = index.get("manifests")
    if (not isinstance(descriptors, list) or len(descriptors) != 1
            or not isinstance(descriptors[0], dict)):
        raise ArchiveIdentityError("expected exactly one image at archive root")
    return descriptors[0]


def select_platform(index):
    descriptors = index.get("manifests")
    if not isinstance(descriptors, list) or not descriptors:
        raise ArchiveIdentityError("missing OCI index descriptors")
    platforms = []
    attestations = []
    seen = set()
    for descriptor in descriptors:
        if not isinstance(descriptor, dict):
            raise ArchiveIdentityError("invalid OCI index descriptor")
        identity = descriptor.get("digest")
        if not isinstance(identity, str) or identity in seen:
            raise ArchiveIdentityError("invalid or duplicate OCI index descriptor")
        seen.add(identity)
        annotations = descriptor.get("annotations", {})
        if not isinstance(annotations, dict):
            raise ArchiveIdentityError("invalid OCI descriptor annotations")
        if annotations.get("vnd.docker.reference.type") == "attestation-manifest":
            attestations.append(descriptor)
        elif "vnd.docker.reference.type" in annotations:
            raise ArchiveIdentityError("unsupported OCI reference type")
        else:
            platforms.append(descriptor)
    if len(platforms) != 1:
        raise ArchiveIdentityError("expected exactly one runnable OCI platform")
    return platforms[0], attestations


def verify_platform(descriptor, config, *, require_platform):
    platform = descriptor.get("platform")
    if config.get("os") != "linux" or config.get("architecture") not in ("amd64", "arm64"):
        raise ArchiveIdentityError("unsupported application platform")
    if "platform" not in descriptor and not require_platform:
        return
    if (not isinstance(platform, dict)
            or platform.get("os") != config["os"]
            or platform.get("architecture") != config["architecture"]
            or platform.get("variant") != config.get("variant")):
        raise ArchiveIdentityError("OCI platform differs from image configuration")


def verify_attestation(archive, descriptor, selected):
    # Scanners never read BuildKit attestations. Only confirm that the archived
    # attestation manifest is intact and refers to the selected image; its
    # in-toto content is BuildKit's format and is deliberately not interpreted.
    if descriptor["annotations"].get("vnd.docker.reference.digest") != selected["digest"]:
        raise ArchiveIdentityError("BuildKit attestation refers to another image")
    archive.descriptor(descriptor, {OCI_MANIFEST})


def verify_oci(archive, docker_manifest, expected_id):
    layout = object_json(archive.read("oci-layout"))
    if layout.get("imageLayoutVersion") != "1.0.0":
        raise ArchiveIdentityError("unsupported OCI archive layout")
    root = single_index_descriptor(image_metadata(archive.read("index.json"), OCI_INDEX))
    _, data = archive.descriptor(root, {OCI_INDEX, OCI_MANIFEST})
    root_annotations = root.get("annotations", {})
    if not isinstance(root_annotations, dict) or "vnd.docker.reference.type" in root_annotations:
        raise ArchiveIdentityError("archive root is an unsupported OCI reference")
    attestations = []
    is_index = root["mediaType"] == OCI_INDEX
    if is_index:
        selected, attestations = select_platform(image_metadata(data, OCI_INDEX))
        _, data = archive.descriptor(selected, {OCI_MANIFEST})
    else:
        selected = root

    manifest = image_metadata(data, OCI_MANIFEST)
    if "artifactType" in manifest or "subject" in manifest:
        raise ArchiveIdentityError("selected OCI manifest is an artifact")
    config_name, config_data = archive.descriptor(manifest.get("config"), {OCI_CONFIG})
    config = object_json(config_data)
    verify_platform(selected, config, require_platform=is_index)
    if is_index and "platform" in root:
        verify_platform(root, config, require_platform=True)
    layers = manifest.get("layers")
    if not isinstance(layers, list) or not layers:
        raise ArchiveIdentityError("invalid OCI image layers")
    layer_names = [archive.descriptor(layer, OCI_LAYERS, read=False)[0] for layer in layers]

    if docker_manifest.get("Config") != config_name or docker_manifest.get("Layers") != layer_names:
        raise ArchiveIdentityError("Docker manifest differs from selected OCI image")
    # A modern Docker ID may name the index or its selected manifest. A daemon
    # reporting a config ID must still satisfy the entire OCI graph verification.
    if expected_id not in (root["digest"], selected["digest"], manifest["config"]["digest"]):
        raise ArchiveIdentityError("expected image ID does not identify selected OCI image")
    for descriptor in attestations:
        verify_attestation(archive, descriptor, selected)


def verify_archive(path, expected_id):
    if not DIGEST.fullmatch(expected_id):
        raise ArchiveIdentityError("invalid expected image ID")
    with tarfile.open(path, mode="r:") as tar:
        archive = Archive(tar)
        manifest = read_json(archive.read("manifest.json"))
        if not isinstance(manifest, list) or len(manifest) != 1 or not isinstance(manifest[0], dict):
            raise ArchiveIdentityError("expected exactly one image in archive manifest")
        if "oci-layout" in archive.members or "index.json" in archive.members:
            # An incomplete or invalid OCI layout cannot be treated as a legacy archive.
            verify_oci(archive, manifest[0], expected_id)
        else:
            config = archive.read(manifest[0].get("Config"))
            object_json(config)
            if digest(config) != expected_id:
                raise ArchiveIdentityError("archive config digest differs from expected image ID")
            layers = manifest[0].get("Layers", [])
            if not isinstance(layers, list):
                raise ArchiveIdentityError("invalid Docker archive layers")
            for layer in layers:
                archive.member(layer)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: verify-image-archive.py ARCHIVE IMAGE_ID")
    try:
        verify_archive(sys.argv[1], sys.argv[2])
    except ArchiveIdentityError as error:
        sys.exit(f"image archive identity FAIL: {error}")
    except (OSError, tarfile.TarError, ValueError, RecursionError, OverflowError):
        # Decode errors may include config content. Never print the exception.
        sys.exit("image archive identity FAIL: unreadable archive or malformed JSON")
