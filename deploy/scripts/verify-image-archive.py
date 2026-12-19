#!/usr/bin/env python3
"""Verify the config identity of a single image saved by the trusted Docker daemon."""

import hashlib
import json
import posixpath
import re
import sys
import tarfile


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


def read_member(archive, members, name):
    matches = [member for member in members if posixpath.normpath(member.name) == name]
    if (len(matches) != 1 or matches[0].name != name
            or matches[0].type not in (tarfile.REGTYPE, tarfile.AREGTYPE)):
        raise ArchiveIdentityError("missing, ambiguous or non-regular archive member")
    with archive.extractfile(matches[0]) as stream:
        return stream.read()


def verify_archive(path, expected_id):
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", expected_id):
        raise ArchiveIdentityError("invalid expected image ID")
    with tarfile.open(path, mode="r:") as archive:
        members = archive.getmembers()
        manifest = read_json(read_member(archive, members, "manifest.json"))
        if not isinstance(manifest, list) or len(manifest) != 1 or not isinstance(manifest[0], dict):
            raise ArchiveIdentityError("expected exactly one image in archive manifest")
        config_name = manifest[0].get("Config")
        if not isinstance(config_name, str) or any(
            part in ("", ".", "..") for part in config_name.split("/")
        ):
            raise ArchiveIdentityError("invalid archive config member")
        config = read_member(archive, members, config_name)
        if not isinstance(read_json(config), dict):
            raise ArchiveIdentityError("expected an image config JSON object")
        if "sha256:" + hashlib.sha256(config).hexdigest() != expected_id:
            raise ArchiveIdentityError("archive config digest differs from expected image ID")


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
