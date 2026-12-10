"""Lewo v2 release evidence codec and public build-input fingerprint."""

from __future__ import annotations

from dataclasses import asdict, dataclass, fields
from datetime import datetime, timedelta
import hashlib
import json
import re
from typing import Mapping


SCHEMA_VERSION = 2
PLATFORM = "linux/amd64"
TARGET = "production"
SCAN_LIFETIME = timedelta(hours=24)

_FIREBASE_ARGS = (
    "VITE_FIREBASE_API_KEY",
    "VITE_FIREBASE_APP_ID",
    "VITE_FIREBASE_AUTH_DOMAIN",
    "VITE_FIREBASE_PROJECT_ID",
)
_ORIGIN_ARG = "VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT"
_GIT_OID = r"[0-9a-f]{40}"
_SHA256 = r"[0-9a-f]{64}"
_OCI_DIGEST = rf"sha256:{_SHA256}"
_UTC_SECOND = r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z"


def _canonical_json(value: object) -> str:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def _nonempty(value: object, name: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"missing or invalid {name}")
    return value


def public_input_fingerprint(
    env: Mapping[str, str | None], *, buildx_version: str, buildkit_version: str
) -> str:
    """Hash effective public production build args and external builder versions.

    See the FingerprintInputs model for the canonical byte encoding and the
    boundary between external configuration and Git tree inputs.
    """
    build_args = {arg: _nonempty(env.get(arg), arg) for arg in _FIREBASE_ARGS}
    origin = env.get(_ORIGIN_ARG)
    if origin not in (None, ""):
        raise ValueError(f"production requires an empty {_ORIGIN_ARG}")
    build_args[_ORIGIN_ARG] = ""
    inputs = {
        "schema_version": SCHEMA_VERSION,
        "platform": PLATFORM,
        "target": TARGET,
        "build_args": build_args,
        "buildx_version": _nonempty(buildx_version, "buildx_version"),
        "buildkit_version": _nonempty(buildkit_version, "buildkit_version"),
    }
    return hashlib.sha256(_canonical_json(inputs).encode("utf-8")).hexdigest()


def _match(value: object, pattern: str, name: str) -> None:
    if not isinstance(value, str) or re.fullmatch(pattern, value) is None:
        raise ValueError(f"invalid {name}")


def _positive_id(value: object, name: str) -> None:
    if type(value) is not int or not 0 < value <= 2**53 - 1:
        raise ValueError(f"invalid {name}")


def _utc_second(value: str, name: str) -> datetime:
    _match(value, _UTC_SECOND, name)
    try:
        return datetime.fromisoformat(value[:-1] + "+00:00")
    except ValueError:
        raise ValueError(f"invalid {name}") from None


def _unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("candidate manifest contains a duplicate JSON key")
    return result


@dataclass(frozen=True)
class CandidateManifest:
    repository: str
    pr_number: int | None
    head_sha: str | None
    base_sha: str | None
    build_sha: str
    build_tree: str
    workflow_sha: str
    policy_sha256: str
    run_id: int
    run_attempt: int
    scanned_at: str
    expires_at: str
    platform: str
    target: str
    public_input_sha256: str
    local_config_id: str
    registry_manifest_digest: str
    sbom_sha256: str
    schema_version: int = SCHEMA_VERSION

    def __post_init__(self) -> None:
        if type(self.schema_version) is not int or self.schema_version != SCHEMA_VERSION:
            raise ValueError("unsupported candidate manifest schema_version")
        if self.platform != PLATFORM or self.target != TARGET:
            raise ValueError("invalid production platform or target")
        _match(self.repository, r"[a-zA-Z0-9-]+/[a-zA-Z0-9_.-]+", "repository")
        _positive_id(self.run_id, "run_id")
        _positive_id(self.run_attempt, "run_attempt")
        if self.pr_number is not None:
            _positive_id(self.pr_number, "pr_number")
            _match(self.head_sha, _GIT_OID, "head_sha")
            _match(self.base_sha, _GIT_OID, "base_sha")
        elif self.head_sha is not None or self.base_sha is not None:
            raise ValueError("recovery candidates require null PR metadata")

        for name in ("build_sha", "build_tree", "workflow_sha"):
            _match(getattr(self, name), _GIT_OID, name)
        for name in ("policy_sha256", "public_input_sha256", "sbom_sha256"):
            _match(getattr(self, name), _SHA256, name)
        for name in ("local_config_id", "registry_manifest_digest"):
            _match(getattr(self, name), _OCI_DIGEST, name)

        scanned_at = _utc_second(self.scanned_at, "scanned_at")
        expires_at = _utc_second(self.expires_at, "expires_at")
        if expires_at - scanned_at != SCAN_LIFETIME:
            raise ValueError("candidate scan lifetime must be 24 hours")

    @classmethod
    def from_json(cls, payload: str | bytes) -> CandidateManifest:
        """Decode and validate the wire fields. Call verify with trusted inputs."""
        try:
            data = json.loads(payload, object_pairs_hook=_unique_object)
        except (json.JSONDecodeError, UnicodeDecodeError):
            raise ValueError("invalid candidate manifest JSON") from None
        if not isinstance(data, dict) or data.keys() != {field.name for field in fields(cls)}:
            raise ValueError("invalid candidate manifest fields")
        return cls(**data)

    def to_json(self) -> str:
        return _canonical_json(asdict(self)) + "\n"

    def verify(self, *, now: datetime, public_input_sha256: str, sbom: bytes) -> None:
        """Check freshness and content with a trusted clock, fingerprint and SBOM bytes."""
        if now.utcoffset() is None:
            raise ValueError("verification time must be timezone-aware")
        if now < _utc_second(self.scanned_at, "scanned_at"):
            raise ValueError("candidate scan is in the future")
        if now >= _utc_second(self.expires_at, "expires_at"):
            raise ValueError("candidate scan has expired")
        if self.public_input_sha256 != public_input_sha256:
            raise ValueError("candidate public input fingerprint mismatch")
        if self.sbom_sha256 != hashlib.sha256(sbom).hexdigest():
            raise ValueError("candidate SBOM checksum mismatch")
