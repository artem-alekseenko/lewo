import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExternalWorkflowBlockCode } from "../contracts/enums.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type { ValidationStageResult } from "../contracts/stages.js";
import type { ImplementationSourceProvenance } from "../contracts/sources.js";
import {
  decodeExactArtifactBinding,
} from "./artifacts.js";
import {
  EXTERNAL_BLOCK_CODE_ORDER,
  EXTERNAL_WORKFLOW_BLOCK_CODES,
} from "../contracts/enums.js";
import { decodeTreeRevision } from "./stages.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";
import type {
  StreamEvidenceView,
  ValidationGateEvidenceV1,
  ValidationResultArtifactV1,
} from "../validation/evidence.js";
import { externalBlockCodesEqual } from "../validate/source-equality.js";

const CLASSIFICATIONS = new Set([
  "passed",
  "failed_domain",
  "blocked_external",
  "failed_technical",
] as const);

const GATE_STATUSES = new Set(["passed", "failed", "not_run"] as const);

/**
 * Strict runtime decoder for validation-result/1.
 * Rejects cast-after-schemaVersion checks.
 */
export function decodeValidationResultArtifactV1(
  value: unknown,
  label = "validation-result/1",
): ValidationResultArtifactV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "classification",
      "externalBlockCodes",
      "treeRevision",
      "gates",
    ],
    label,
  );
  if (value.schemaVersion !== "validation-result/1") {
    failDecode(`${label}.schemaVersion: expected validation-result/1`);
  }
  if (
    typeof value.classification !== "string" ||
    !CLASSIFICATIONS.has(value.classification as never)
  ) {
    failDecode(`${label}.classification: invalid`);
  }
  if (!Array.isArray(value.externalBlockCodes)) {
    failDecode(`${label}.externalBlockCodes: must be an array`);
  }
  const externalBlockCodes = decodeExternalBlockCodeList(
    value.externalBlockCodes,
    `${label}.externalBlockCodes`,
  );
  const treeRevision =
    value.treeRevision === null
      ? null
      : decodeTreeRevision(value.treeRevision, `${label}.treeRevision`);
  if (!Array.isArray(value.gates)) {
    failDecode(`${label}.gates: must be an array`);
  }
  const gates = value.gates.map((gate, index) =>
    decodeGateEvidence(gate, `${label}.gates[${index}]`),
  );

  const artifact: ValidationResultArtifactV1 = {
    schemaVersion: "validation-result/1",
    classification: value.classification as ValidationResultArtifactV1["classification"],
    externalBlockCodes,
    treeRevision,
    gates,
  };
  assertInternalConsistency(artifact, label);
  return artifact;
}

function decodeExternalBlockCodeList(
  value: unknown[],
  label: string,
): readonly ExternalWorkflowBlockCode[] {
  const allowed = new Set<string>(EXTERNAL_WORKFLOW_BLOCK_CODES);
  const seen = new Set<ExternalWorkflowBlockCode>();
  for (let i = 0; i < value.length; i += 1) {
    const item = value[i];
    if (typeof item !== "string" || !allowed.has(item)) {
      failDecode(`${label}[${i}]: invalid ExternalWorkflowBlockCode`);
    }
    seen.add(item as ExternalWorkflowBlockCode);
  }
  const canonical = EXTERNAL_BLOCK_CODE_ORDER.filter((code) => seen.has(code));
  if (value.length !== canonical.length) {
    failDecode(`${label}: duplicates are not allowed`);
  }
  for (let i = 0; i < canonical.length; i += 1) {
    if (value[i] !== canonical[i]) {
      failDecode(
        `${label}: must be canonical sorted and deduplicated (${canonical.join(",")})`,
      );
    }
  }
  return canonical;
}

function decodeGateEvidence(
  value: unknown,
  label: string,
): ValidationGateEvidenceV1 {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "id",
      "commandIdentity",
      "argv",
      "required",
      "selectionReason",
      "status",
      "exitCode",
      "signal",
      "terminationReason",
      "failureClass",
      "externalBlockCodes",
      "notes",
      "log",
      "logMeta",
    ],
    label,
  );
  if (typeof value.id !== "string" || value.id.length === 0) {
    failDecode(`${label}.id: invalid`);
  }
  if (typeof value.commandIdentity !== "string") {
    failDecode(`${label}.commandIdentity: invalid`);
  }
  if (!Array.isArray(value.argv) || !value.argv.every((a) => typeof a === "string")) {
    failDecode(`${label}.argv: must be string[]`);
  }
  if (value.required !== true) {
    failDecode(`${label}.required: must be true`);
  }
  if (typeof value.selectionReason !== "string") {
    failDecode(`${label}.selectionReason: invalid`);
  }
  if (
    typeof value.status !== "string" ||
    !GATE_STATUSES.has(value.status as never)
  ) {
    failDecode(`${label}.status: invalid`);
  }
  if (
    !(
      value.exitCode === null ||
      (typeof value.exitCode === "number" && Number.isInteger(value.exitCode))
    )
  ) {
    failDecode(`${label}.exitCode: must be integer or null`);
  }
  if (
    !(
      value.signal === null ||
      typeof value.signal === "string"
    )
  ) {
    failDecode(`${label}.signal: invalid`);
  }
  if (typeof value.terminationReason !== "string") {
    failDecode(`${label}.terminationReason: invalid`);
  }
  if (
    !(
      value.failureClass === null ||
      typeof value.failureClass === "string"
    )
  ) {
    failDecode(`${label}.failureClass: invalid`);
  }
  if (!Array.isArray(value.externalBlockCodes)) {
    failDecode(`${label}.externalBlockCodes: must be an array`);
  }
  const gateCodes = decodeExternalBlockCodeList(
    value.externalBlockCodes,
    `${label}.externalBlockCodes`,
  );
  if (typeof value.notes !== "string") {
    failDecode(`${label}.notes: invalid`);
  }

  let log: ArtifactBinding | null = null;
  let logMeta: StreamEvidenceView | null = null;
  if (value.status === "not_run") {
    if (value.log !== null || value.logMeta !== null) {
      failDecode(`${label}: not_run must not carry log binding`);
    }
  } else {
    if (value.log === null) {
      failDecode(`${label}: executed gate requires log ArtifactBinding`);
    }
    log = decodeExactArtifactBinding(value.log, `${label}.log`);
    logMeta = decodeLogMeta(value.logMeta, `${label}.logMeta`);
  }

  return {
    id: value.id,
    commandIdentity: value.commandIdentity,
    argv: value.argv as string[],
    required: true,
    selectionReason: value.selectionReason,
    status: value.status as ValidationGateEvidenceV1["status"],
    exitCode: value.exitCode as number | null,
    signal: value.signal as NodeJS.Signals | null,
    terminationReason: value.terminationReason,
    failureClass: value.failureClass as string | null,
    externalBlockCodes: gateCodes,
    notes: value.notes,
    log,
    logMeta,
  };
}

function decodeLogMeta(value: unknown, label: string): StreamEvidenceView {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "capturedByteLength",
      "observedByteLength",
      "truncated",
      "capturedSha256",
    ],
    label,
  );
  if (
    typeof value.capturedByteLength !== "number" ||
    typeof value.observedByteLength !== "number" ||
    typeof value.truncated !== "boolean" ||
    typeof value.capturedSha256 !== "string" ||
    !/^sha256:[0-9a-f]{64}$/.test(value.capturedSha256)
  ) {
    failDecode(`${label}: invalid StreamEvidenceView`);
  }
  return {
    capturedByteLength: value.capturedByteLength,
    observedByteLength: value.observedByteLength,
    truncated: value.truncated,
    capturedSha256: value.capturedSha256 as `sha256:${string}`,
  };
}

function assertInternalConsistency(
  artifact: ValidationResultArtifactV1,
  label: string,
): void {
  const { classification, gates, externalBlockCodes, treeRevision } = artifact;

  if (classification === "passed") {
    if (treeRevision === null) {
      failDecode(`${label}: passed requires treeRevision`);
    }
    if (externalBlockCodes.length !== 0) {
      failDecode(`${label}: passed must not carry externalBlockCodes`);
    }
    if (gates.length === 0 || !gates.every((g) => g.status === "passed")) {
      failDecode(`${label}: passed requires all required gates passed`);
    }
  } else if (classification === "blocked_external") {
    if (treeRevision === null) {
      failDecode(`${label}: blocked_external requires treeRevision`);
    }
    if (externalBlockCodes.length === 0) {
      failDecode(`${label}: blocked_external requires non-empty codes`);
    }
    // At least one gate must carry external failure class or not_run after blocker.
    const hasExternal = gates.some(
      (g) =>
        g.failureClass === "external" ||
        g.externalBlockCodes.length > 0,
    );
    if (!hasExternal) {
      failDecode(
        `${label}: blocked_external gate combination inconsistent with classification`,
      );
    }
  } else if (
    classification === "failed_domain" ||
    classification === "failed_technical"
  ) {
    if (treeRevision !== null) {
      failDecode(`${label}: ${classification} must not carry treeRevision`);
    }
    if (externalBlockCodes.length !== 0) {
      failDecode(
        `${label}: ${classification} must not carry externalBlockCodes`,
      );
    }
  }

  if (classification === "failed_domain") {
    if (!gates.some((g) => g.failureClass === "domain")) {
      failDecode(
        `${label}: failed_domain requires a domain failure among gates`,
      );
    }
  }
}

/**
 * Prove ValidationStageResult is semantically consistent with its durable
 * validation-result artifact (and optional ImplementationSourceProvenance).
 */
export function assertValidationResultConsistentWithStage(input: {
  stage: ValidationStageResult;
  artifact: ValidationResultArtifactV1;
  label?: string;
}): void {
  const label = input.label ?? "ValidationStageResult↔validation-result";
  const { stage, artifact } = input;

  if (stage.kind !== artifact.classification) {
    failDecode(
      `${label}: stage.kind ${stage.kind} ≠ artifact.classification ${artifact.classification}`,
    );
  }

  switch (stage.kind) {
    case "passed": {
      if (artifact.treeRevision !== stage.validatedTreeRevision) {
        failDecode(`${label}: TreeRevision mismatch for passed`);
      }
      if (artifact.externalBlockCodes.length !== 0) {
        failDecode(`${label}: passed artifact has externalBlockCodes`);
      }
      break;
    }
    case "blocked_external": {
      if (artifact.treeRevision !== stage.measuredTreeRevision) {
        failDecode(`${label}: TreeRevision mismatch for blocked_external`);
      }
      if (
        !externalBlockCodesEqual(
          [...artifact.externalBlockCodes],
          [...stage.externalBlockCodes],
        )
      ) {
        failDecode(`${label}: externalBlockCodes mismatch`);
      }
      break;
    }
    case "failed_domain":
    case "failed_technical":
      if (artifact.treeRevision !== null) {
        failDecode(`${label}: failure stage artifact must not carry TreeRevision`);
      }
      break;
    default: {
      const _exhaustive: never = stage;
      void _exhaustive;
    }
  }
}

/**
 * Prove ImplementationSourceProvenance is consistent with the durable
 * validation-result artifact. Rejects passed↔blocked substitution.
 */
export function assertValidationResultConsistentWithSource(input: {
  source: ImplementationSourceProvenance;
  artifact: ValidationResultArtifactV1;
  label?: string;
}): void {
  const label = input.label ?? "source↔validation-result";
  const { source, artifact } = input;

  if (source.kind !== "validation") {
    failDecode(`${label}: source is not validation`);
  }

  if (source.validationKind !== artifact.classification) {
    failDecode(
      `${label}: source.validationKind ${source.validationKind} ≠ artifact.classification ${artifact.classification}`,
    );
  }

  if (artifact.treeRevision !== source.treeRevision) {
    failDecode(`${label}: TreeRevision mismatch`);
  }

  if (source.validationKind === "passed") {
    if (artifact.externalBlockCodes.length !== 0) {
      failDecode(`${label}: passed source/artifact has externalBlockCodes`);
    }
  } else if (
    !externalBlockCodesEqual(
      [...artifact.externalBlockCodes],
      [...source.externalBlockCodes],
    )
  ) {
    failDecode(`${label}: externalBlockCodes mismatch`);
  }
}
