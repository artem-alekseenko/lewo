#!/usr/bin/env python3
"""Verify zero AI/media evidence for language-profile onboarding (T296).

FR-COST-001: this feature MUST invoke no AI generation, image generation, TTS,
speech recognition, pronunciation assessment, or paid per-request AI or media
operation.

The checker fails closed when any of the following cannot be verified:

1. No AI/media dependency or provider configuration was added to product
   manifests, lockfiles, deploy configuration, or application source.
2. No AI/media request metric or recorded invocation exists in the capacity
   run (k6 summary).
3. The cost worksheet records zero paid per-request AI/media operations.

Does not evaluate SC-007 latency gates and does not enforce the USD 100/month
ceiling (those remain parse-k6-thresholds.py and validate-feature-cost.py).
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import math
import re
import sys
import tomllib
from decimal import Decimal
from pathlib import Path
from typing import Any, Iterable, Mapping, Sequence, TextIO
from urllib.parse import urlparse

PROG = "verify-zero-ai-media"
COST_BLOCK = "paid_per_request_ai_media"
COST_VALIDATOR_SCRIPT = Path(__file__).with_name("validate-feature-cost.py")

FORBIDDEN_PACKAGES = frozenset(
    {
        "ai",
        "assemblyai",
        "async-openai",
        "anthropic",
        "@anthropic-ai/sdk",
        "@aws-sdk/client-polly",
        "@aws-sdk/client-transcribe",
        "@aws-sdk/client-transcribe-streaming",
        "@firebase/ai",
        "@google-cloud/aiplatform",
        "@google-cloud/speech",
        "@google-cloud/text-to-speech",
        "@google-cloud/vertexai",
        "@langchain/core",
        "@langchain/openai",
        "aws-sdk-polly",
        "aws-sdk-transcribe",
        "aws-sdk-transcribestreaming",
        "cohere",
        "cohere-ai",
        "deepgram-sdk",
        "elevenlabs",
        "groq-sdk",
        "gtts",
        "huggingface-hub",
        "langchain",
        "llama-cpp-python",
        "microsoft-cognitiveservices-speech-sdk",
        "mistralai",
        "ollama",
        "openai",
        "openai-api",
        "openai-api-rs",
        "openai-whisper",
        "replicate",
        "stability-sdk",
        "tiktoken",
        "transformers",
        "whisper",
    }
)

FORBIDDEN_PACKAGE_PREFIXES = (
    "openai",
    "anthropic",
    "elevenlabs",
    "langchain",
    "tiktoken",
    "whisper",
    "ollama",
    "cohere",
    "replicate",
    "mistralai",
    "groq",
    "deepgram",
    "assemblyai",
    "huggingface",
    "vertexai",
    "google-cloud-aiplatform",
    "google-cloud-speech",
    "google-cloud-texttospeech",
    "aws-sdk-bedrock",
    "aws-sdk-client-polly",
    "aws-sdk-client-transcribe",
    "aws-sdk-polly",
    "aws-sdk-transcribe",
    "aws-sdk-transcribestreaming",
    "azure-cognitiveservices-speech",
    "azure-cognitiveservices-vision",
    "microsoft-cognitiveservices-speech",
)

# Direct product manifests must reject @firebase/ai. A nested lockfile entry
# may exist only as a transitive install of the Firebase umbrella package.
TRANSITIVE_FIREBASE_AI_PACKAGE = "@firebase/ai"
NPM_ROOT_LOCKFILE_PATHS = frozenset({"", "."})

REQUIRED_ONBOARDING_METRICS = (
    "onboarding_interactive",
    "onboarding_save",
    "onboarding_sessions",
)
REQUIRED_ONBOARDING_METRIC_VALUES: dict[str, tuple[str, ...]] = {
    "onboarding_interactive": ("count", "p(95)"),
    "onboarding_save": ("count", "p(99)"),
    "onboarding_sessions": ("count",),
}

FORBIDDEN_IDENTIFIER_TOKENS = frozenset(
    {
        "ai",
        "assemblyai",
        "anthropic",
        "bedrock",
        "cohere",
        "dalle",
        "deepgram",
        "deepseek",
        "elevenlabs",
        "genai",
        "gemini",
        "groq",
        "huggingface",
        "imagen",
        "langchain",
        "mistral",
        "ollama",
        "openai",
        "polly",
        "pronunciation",
        "replicate",
        "speech",
        "stt",
        "texttospeech",
        "transcribe",
        "tts",
        "vertexai",
        "whisper",
    }
)

MEDIA_COMPANION_TOKENS = frozenset(
    {
        "call",
        "calls",
        "cost",
        "generation",
        "invocation",
        "invocations",
        "operation",
        "operations",
        "paid",
        "request",
        "requests",
    }
)

MEDIA_KIND_TOKENS = frozenset(
    {
        "audio",
        "image",
        "images",
        "media",
        "video",
        "videos",
        "voice",
        "voices",
    }
)

FORBIDDEN_ENV_PREFIXES = (
    "ANTHROPIC_",
    "ASSEMBLYAI_",
    "AWS_BEDROCK_",
    "AWS_POLLY_",
    "AWS_TRANSCRIBE_",
    "AMAZON_POLLY_",
    "AZURE_OPENAI_",
    "COHERE_",
    "DEEPGRAM_",
    "DEEPSEEK_",
    "ELEVENLABS_",
    "ELEVEN_API",
    "GEMINI_",
    "GOOGLE_AI_",
    "GROQ_",
    "HUGGINGFACE_",
    "MISTRAL_",
    "OLLAMA_",
    "OPENAI_",
    "REPLICATE_",
    "TOGETHER_",
    "VERTEX_AI_",
    "WHISPER_",
)

FORBIDDEN_ENV_EXACT = frozenset(
    {
        "HF_TOKEN",
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "ELEVEN_API_KEY",
    }
)

AWS_MEDIA_SERVICE_HOST_LABELS = frozenset(
    {
        "polly",
        "polly-fips",
        "transcribe",
        "transcribe-fips",
        "transcribestreaming",
        "transcribestreaming-fips",
    }
)

FORBIDDEN_HOSTS = frozenset(
    {
        "api.anthropic.com",
        "api.assemblyai.com",
        "api.cohere.ai",
        "api.deepgram.com",
        "api.deepseek.com",
        "api.elevenlabs.io",
        "api.groq.com",
        "api.mistral.ai",
        "api.openai.com",
        "api.replicate.com",
        "api.together.xyz",
        "generativelanguage.googleapis.com",
        "openai.azure.com",
        "polly.amazonaws.com",
        "speech.googleapis.com",
        "texttospeech.googleapis.com",
        "transcribe.amazonaws.com",
        "transcribestreaming.amazonaws.com",
    }
)

FORBIDDEN_SOURCE_MODULES = (
    "firebase/ai",
    "@firebase/ai",
    "openai",
    "anthropic",
    "@anthropic-ai/sdk",
    "@aws-sdk/client-polly",
    "@aws-sdk/client-transcribe",
    "elevenlabs",
    "langchain",
    "tiktoken",
    "whisper",
)
_FORBIDDEN_SOURCE_MODULE_ALT = "|".join(
    re.escape(name) for name in FORBIDDEN_SOURCE_MODULES
)
SOURCE_IMPORT_RE = re.compile(
    rf"""(?:from|import)\s+["'](?:{_FORBIDDEN_SOURCE_MODULE_ALT})["']""",
    re.IGNORECASE,
)
DYNAMIC_SOURCE_IMPORT_RE = re.compile(
    rf"""(?:import|require)\s*\(\s*["'](?:{_FORBIDDEN_SOURCE_MODULE_ALT})["']""",
    re.IGNORECASE,
)
ENV_INTERPOLATION_RE = re.compile(r"\$\{([A-Za-z_][A-Za-z0-9_]*)")
ENV_ASSIGNMENT_RE = re.compile(
    r"^(?:export\s+|ARG\s+|ENV\s+)?([A-Z][A-Z0-9_]{2,})=",
    re.MULTILINE,
)
COMPOSE_KEY_RE = re.compile(r"^\s+([A-Z][A-Z0-9_]{2,}):\s*", re.MULTILINE)
IMAGE_RE = re.compile(r"^\s+image:\s*(\S+)", re.MULTILINE)
URL_RE = re.compile(r"https?://[^\s\"'`<>]+", re.IGNORECASE)
CAMEL_RE = re.compile(r"[A-Z]?[a-z]+|[A-Z]+(?![a-z])|\d+")
TOKEN_RE = re.compile(r"[^a-z0-9]+")
NPM_TABLES = ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies")
TOML_DEP_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
MANIFEST_GLOBS = (
    "backend/Cargo.toml",
    "backend/crates/*/Cargo.toml",
    "backend/dependency-probes/Cargo.toml",
    "web/package.json",
)
CONFIG_PATHS = (
    "deploy/compose.yaml",
    "deploy/compose.recovery.yaml",
    "deploy/Containerfile",
    "deploy/otel/otel-collector.yaml",
    "deploy/scripts/run-k6.sh",
    "deploy/k6/onboarding_capacity.js",
    "deploy/k6/wait_and_run.sh",
)
SOURCE_GLOBS = (
    "web/src/**/*.ts",
    "web/src/**/*.vue",
    "web/src/**/*.js",
    "backend/crates/*/src/**/*.rs",
)


class ZeroAiError(Exception):
    """Unusable or violating zero-AI/media evidence."""


def load_cost_validator() -> Any:
    path = COST_VALIDATOR_SCRIPT
    spec = importlib.util.spec_from_file_location("validate_feature_cost_t296", path)
    if spec is None or spec.loader is None:
        raise ZeroAiError(f"cost validator is not readable: {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def is_finite_number(value: Any) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def text_has_forbidden_source_import(text: str) -> bool:
    return (
        SOURCE_IMPORT_RE.search(text) is not None
        or DYNAMIC_SOURCE_IMPORT_RE.search(text) is not None
    )


def identifier_tokens(name: str) -> set[str]:
    tokens: set[str] = set()
    lowered = name.lower()
    for part in TOKEN_RE.split(lowered):
        if part:
            tokens.add(part)
    for part in CAMEL_RE.findall(name):
        if part.isascii() and not part.isdigit():
            tokens.add(part.lower())
    return tokens


def identifier_is_forbidden(name: str) -> bool:
    tokens = identifier_tokens(name)
    if tokens & FORBIDDEN_IDENTIFIER_TOKENS:
        return True
    companions = tokens & MEDIA_COMPANION_TOKENS
    if not companions:
        return False
    return bool(tokens & MEDIA_KIND_TOKENS)


def normalize_package_name(name: str) -> str:
    text = name.strip().lower().strip("/")
    if text.startswith("node_modules/"):
        text = text[len("node_modules/") :]
    return text


def package_is_forbidden(name: str) -> bool:
    normalized = normalize_package_name(name)
    if not normalized:
        return False
    if normalized in FORBIDDEN_PACKAGES:
        return True
    base = normalized.rsplit("/", 1)[-1]
    if "/" not in normalized and base in FORBIDDEN_PACKAGES:
        return True
    compact = normalized.lstrip("@").replace("/", "-")
    for prefix in FORBIDDEN_PACKAGE_PREFIXES:
        if compact == prefix or compact.startswith(f"{prefix}-"):
            return True
    return False


def lockfile_entry_is_nested(path: str) -> bool:
    return path not in NPM_ROOT_LOCKFILE_PATHS


def is_transitive_firebase_ai_lockfile_entry(name: str, path: str) -> bool:
    if normalize_package_name(name) != TRANSITIVE_FIREBASE_AI_PACKAGE:
        return False
    return lockfile_entry_is_nested(path)


def env_is_forbidden(name: str) -> bool:
    key = name.strip().upper()
    if key in FORBIDDEN_ENV_EXACT:
        return True
    return any(key.startswith(prefix) for prefix in FORBIDDEN_ENV_PREFIXES)


def aws_media_service_host(host: str) -> bool:
    if not host.endswith(".amazonaws.com"):
        return False
    label = host.split(".", 1)[0]
    return label in AWS_MEDIA_SERVICE_HOST_LABELS


def url_is_forbidden(value: str) -> bool:
    try:
        parsed = urlparse(value)
    except ValueError:
        return False
    host = (parsed.hostname or "").lower()
    if host in FORBIDDEN_HOSTS:
        return True
    if host.endswith(".openai.azure.com") or host.endswith(".tts.speech.microsoft.com"):
        return True
    if aws_media_service_host(host):
        return True
    return False


def collect_urls(text: str) -> list[str]:
    return URL_RE.findall(text)


def as_non_negative_int(value: Any, field: str) -> int:
    if isinstance(value, bool) or value is None:
        raise ZeroAiError(f"{field} must be a non-negative integer")
    if isinstance(value, int):
        number = value
    elif isinstance(value, Decimal) and value == value.to_integral_value():
        number = int(value)
    elif isinstance(value, str):
        if not re.fullmatch(r"-?[0-9]+", value):
            raise ZeroAiError(f"{field} must be a non-negative integer")
        number = int(value)
    else:
        raise ZeroAiError(f"{field} must be a non-negative integer")
    if number < 0:
        raise ZeroAiError(f"{field} must be a non-negative integer")
    return number


def read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ZeroAiError(f"not readable: {path}") from exc


def load_json_object(raw: str, label: str) -> Mapping[str, Any]:
    text = raw.lstrip("\ufeff").strip()
    if text == "":
        raise ZeroAiError(f"{label} is empty")
    try:
        payload = json.loads(text)
    except json.JSONDecodeError as exc:
        raise ZeroAiError(f"{label} is not valid JSON: {exc.msg}") from exc
    if not isinstance(payload, dict):
        raise ZeroAiError(f"{label} must be a JSON object")
    return payload


def load_toml_mapping(path: Path) -> Mapping[str, Any]:
    try:
        data = tomllib.loads(read_text(path))
    except tomllib.TOMLDecodeError as exc:
        raise ZeroAiError(f"TOML is not usable: {path}: {exc}") from exc
    if not isinstance(data, dict):
        raise ZeroAiError(f"TOML must be a mapping: {path}")
    return data


def dependency_names_from_toml(document: Mapping[str, Any]) -> list[str]:
    names: list[str] = []
    for table_name in TOML_DEP_TABLES:
        table = document.get(table_name)
        if isinstance(table, dict):
            names.extend(str(key) for key in table)
    workspace = document.get("workspace")
    if isinstance(workspace, dict):
        table = workspace.get("dependencies")
        if isinstance(table, dict):
            names.extend(str(key) for key in table)
    return names


def cargo_lock_package_names(document: Mapping[str, Any]) -> list[str]:
    packages = document.get("package")
    names: list[str] = []
    if isinstance(packages, list):
        for item in packages:
            if isinstance(item, dict) and isinstance(item.get("name"), str):
                names.append(item["name"])
    elif isinstance(packages, dict) and isinstance(packages.get("name"), str):
        names.append(packages["name"])
    return names


def npm_dependency_names(document: Mapping[str, Any]) -> list[str]:
    names: list[str] = []
    for table_name in NPM_TABLES:
        table = document.get(table_name)
        if isinstance(table, dict):
            names.extend(str(key) for key in table)
    packages = document.get("packages")
    if isinstance(packages, dict):
        for path, meta in packages.items():
            if isinstance(meta, dict) and isinstance(meta.get("name"), str):
                names.append(meta["name"])
            elif isinstance(path, str) and path:
                names.append(path)
    return names


def scan_packages(names: Iterable[str], origin: str, findings: list[str]) -> None:
    for name in names:
        if package_is_forbidden(name):
            findings.append(f"{origin} dependency {name}")


def scan_npm_lockfile(
    document: Mapping[str, Any], origin: str, findings: list[str]
) -> None:
    for table_name in NPM_TABLES:
        table = document.get(table_name)
        if isinstance(table, dict):
            scan_packages((str(key) for key in table), origin, findings)
    packages = document.get("packages")
    if not isinstance(packages, dict):
        return
    for path, meta in packages.items():
        path_text = path if isinstance(path, str) else str(path)
        if not lockfile_entry_is_nested(path_text):
            if isinstance(meta, dict):
                for table_name in NPM_TABLES:
                    table = meta.get(table_name)
                    if isinstance(table, dict):
                        scan_packages((str(key) for key in table), origin, findings)
            continue
        names: list[str] = []
        if isinstance(meta, dict) and isinstance(meta.get("name"), str):
            names.append(meta["name"])
        elif path_text:
            names.append(path_text)
        for name in names:
            if is_transitive_firebase_ai_lockfile_entry(name, path_text):
                continue
            if package_is_forbidden(name):
                findings.append(f"{origin} dependency {name}")


def scan_env_names(names: Iterable[str], origin: str, findings: list[str]) -> None:
    for name in names:
        if env_is_forbidden(name):
            findings.append(f"{origin} provider configuration {name}")


def scan_text_config(text: str, origin: str, findings: list[str]) -> None:
    env_names = set(ENV_INTERPOLATION_RE.findall(text))
    env_names.update(ENV_ASSIGNMENT_RE.findall(text))
    env_names.update(COMPOSE_KEY_RE.findall(text))
    scan_env_names(env_names, origin, findings)
    for match in IMAGE_RE.findall(text):
        image = match.strip().strip("\"'")
        if package_is_forbidden(image.split(":")[0].split("@")[0].rsplit("/", 1)[-1]):
            findings.append(f"{origin} image {image}")
        if url_is_forbidden(image) or any(
            host in image.lower() for host in FORBIDDEN_HOSTS
        ):
            findings.append(f"{origin} image {image}")
    for url in collect_urls(text):
        if url_is_forbidden(url):
            findings.append(f"{origin} URL {url}")
    if text_has_forbidden_source_import(text):
        findings.append(f"{origin} AI/media import")


def iter_repo_files(repo_root: Path, relative_globs: Sequence[str]) -> list[Path]:
    files: list[Path] = []
    for pattern in relative_globs:
        files.extend(sorted(repo_root.glob(pattern)))
    return files


def verify_dependencies_and_config(repo_root: Path) -> list[str]:
    findings: list[str] = []
    if not repo_root.is_dir():
        raise ZeroAiError(f"repository root is not a directory: {repo_root}")

    for relative in MANIFEST_GLOBS:
        for path in iter_repo_files(repo_root, (relative,)):
            origin = str(path.relative_to(repo_root))
            if path.suffix == ".toml":
                scan_packages(dependency_names_from_toml(load_toml_mapping(path)), origin, findings)
            elif path.name == "package.json":
                scan_packages(npm_dependency_names(load_json_object(read_text(path), origin)), origin, findings)

    cargo_lock = repo_root / "backend" / "Cargo.lock"
    if cargo_lock.is_file():
        scan_packages(
            cargo_lock_package_names(load_toml_mapping(cargo_lock)),
            "backend/Cargo.lock",
            findings,
        )
    else:
        raise ZeroAiError("backend/Cargo.lock is missing")

    npm_lock = repo_root / "web" / "package-lock.json"
    if npm_lock.is_file():
        scan_npm_lockfile(
            load_json_object(read_text(npm_lock), "web/package-lock.json"),
            "web/package-lock.json",
            findings,
        )
    else:
        raise ZeroAiError("web/package-lock.json is missing")

    for relative in CONFIG_PATHS:
        path = repo_root / relative
        if not path.is_file():
            raise ZeroAiError(f"{relative} is missing")
        scan_text_config(read_text(path), relative, findings)

    for path in iter_repo_files(repo_root, SOURCE_GLOBS):
        origin = str(path.relative_to(repo_root))
        scan_text_config(read_text(path), origin, findings)

    return findings


def walk_capacity_payload(
    value: Any, findings: list[str], path: str = "$"
) -> None:
    if isinstance(value, dict):
        for key, child in value.items():
            key_text = str(key)
            child_path = f"{path}.{key_text}"
            if identifier_is_forbidden(key_text):
                findings.append(f"capacity run key {child_path}")
            if isinstance(child, str):
                if url_is_forbidden(child):
                    findings.append(f"capacity run URL {child_path}={child}")
                for url in collect_urls(child):
                    if url_is_forbidden(url):
                        findings.append(f"capacity run URL {child_path}={url}")
            walk_capacity_payload(child, findings, child_path)
        return
    if isinstance(value, list):
        for index, child in enumerate(value):
            walk_capacity_payload(child, findings, f"{path}[{index}]")
        return
    if isinstance(value, str):
        if url_is_forbidden(value):
            findings.append(f"capacity run URL {path}={value}")
        for url in collect_urls(value):
            if url_is_forbidden(url):
                findings.append(f"capacity run URL {path}={url}")


def require_root_group_run_identity(root_group: Any) -> None:
    if not isinstance(root_group, dict) or not root_group:
        raise ZeroAiError(
            "k6 summary must be a raw k6 capacity summary with root_group run identity"
        )
    identity = root_group.get("id")
    if not isinstance(identity, str) or identity.strip() == "":
        raise ZeroAiError(
            "k6 summary must be a raw k6 capacity summary with non-empty root_group run identity"
        )


def require_metric_values(name: str, metric: Any) -> None:
    if not isinstance(metric, dict) or not metric:
        raise ZeroAiError(f"k6 summary metric {name} must be a non-empty object")
    values = metric.get("values")
    if not isinstance(values, dict) or not values:
        raise ZeroAiError(f"k6 summary metric {name} must include a values mapping")
    required = REQUIRED_ONBOARDING_METRIC_VALUES[name]
    missing = [key for key in required if key not in values]
    if missing:
        raise ZeroAiError(
            f"k6 summary metric {name} is missing required measurements: "
            + ", ".join(missing)
        )
    for key in required:
        if not is_finite_number(values.get(key)):
            raise ZeroAiError(
                f"k6 summary metric {name}.values.{key} must be a finite number"
            )


def require_raw_k6_capacity_summary(payload: Mapping[str, Any]) -> Mapping[str, Any]:
    require_root_group_run_identity(payload.get("root_group"))
    metrics = payload.get("metrics")
    if not isinstance(metrics, dict):
        raise ZeroAiError(
            "k6 summary must be a raw k6 capacity summary with a metrics mapping"
        )
    missing = [name for name in REQUIRED_ONBOARDING_METRICS if name not in metrics]
    if missing:
        raise ZeroAiError(
            "k6 summary is missing expected onboarding metrics: " + ", ".join(missing)
        )
    for name in REQUIRED_ONBOARDING_METRICS:
        require_metric_values(name, metrics.get(name))
    return metrics


def verify_capacity_run(payload: Mapping[str, Any]) -> list[str]:
    findings: list[str] = []
    metrics = require_raw_k6_capacity_summary(payload)
    walk_capacity_payload(payload, findings)
    for name in metrics:
        if identifier_is_forbidden(str(name)):
            findings.append(f"capacity run metric {name}")
    return findings


def verify_cost_zeros(document: Mapping[str, Any], validator: Any) -> list[str]:
    findings: list[str] = []
    block = document.get(COST_BLOCK)
    if not validator.is_mapping(block):
        raise ZeroAiError(f"{COST_BLOCK} must be a mapping recording zero paid operations")
    operations = as_non_negative_int(
        block.get("operations_per_month"),
        f"{COST_BLOCK}.operations_per_month",
    )
    usd = validator.as_money(
        block.get("usd_per_month"),
        f"{COST_BLOCK}.usd_per_month",
    )
    if operations != 0:
        findings.append(
            f"{COST_BLOCK}.operations_per_month={operations} (must be 0)"
        )
    if usd != Decimal("0"):
        findings.append(
            f"{COST_BLOCK}.usd_per_month={validator.format_usd(usd)} (must be USD 0.00)"
        )
    return findings


def evaluate(
    repo_root: Path,
    cost_inputs: Path,
    payload: Mapping[str, Any],
    validator: Any | None = None,
) -> tuple[int, str]:
    cost_module = validator if validator is not None else load_cost_validator()
    findings: list[str] = []
    findings.extend(verify_dependencies_and_config(repo_root))
    findings.extend(verify_capacity_run(payload))
    document = cost_module.load_document(read_text(cost_inputs))
    findings.extend(verify_cost_zeros(document, cost_module))
    if findings:
        unique = list(dict.fromkeys(findings))
        return (
            1,
            f"{PROG} FAIL: AI/media evidence present: " + "; ".join(unique),
        )
    return (
        0,
        (
            f"{PROG} OK: no AI/media dependency or provider configuration; "
            "capacity run has no AI/media metric or recorded invocation; "
            f"{COST_BLOCK} operations_per_month=0 usd_per_month=USD 0.00"
        ),
    )


def read_summary(path: str, stdin: TextIO) -> str:
    if path == "-":
        return stdin.read()
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.read()
    except OSError as exc:
        raise ZeroAiError(f"k6 summary is not readable: {path}") from exc


def default_repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    repo_root = default_repo_root()
    parser = argparse.ArgumentParser(
        prog=PROG,
        description=(
            "Fail when AI/media dependencies, provider configuration, capacity-run "
            "metrics/invocations, or paid per-request AI/media cost are present. "
            "Does not evaluate SC-007 latency or the USD 100/month ceiling."
        ),
    )
    parser.add_argument(
        "summary",
        help="k6 handleSummary JSON path, or - for stdin",
    )
    parser.add_argument(
        "--repo-root",
        default=str(repo_root),
        help="repository root containing backend/, web/, and deploy/ (default: %(default)s)",
    )
    parser.add_argument(
        "--cost-inputs",
        default=str(repo_root / "deploy" / "cost" / "feature-cost-inputs.yaml"),
        help="path to feature-cost-inputs.yaml (default: %(default)s)",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, stdin: TextIO | None = None) -> int:
    args = parse_args(argv)
    input_stream = sys.stdin if stdin is None else stdin
    try:
        payload = load_json_object(read_summary(args.summary, input_stream), "k6 summary")
        exit_code, message = evaluate(
            Path(args.repo_root),
            Path(args.cost_inputs),
            payload,
        )
    except ZeroAiError as exc:
        print(f"{PROG} FAIL: {exc}", file=sys.stderr)
        return 1
    stream = sys.stdout if exit_code == 0 else sys.stderr
    print(message, file=stream)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
