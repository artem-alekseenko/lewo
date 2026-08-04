import type { ArtifactBinding } from "../contracts/artifacts.js";
import type { ExecutionScopeKey } from "../contracts/identifiers.js";
import { DecodeError } from "../decode/errors.js";
import { decodeValidationGateLogBytes } from "../decode/validation-gate-log.js";
import { decodeValidationResultArtifactV1 } from "../decode/validation-result.js";
import { failBoundary } from "../storage/errors.js";
import type { ArtifactStore } from "../storage/filesystem-artifact-store.js";
import { sha256HexDigest } from "../validate/hash.js";
import type { ValidationResultArtifactV1 } from "./evidence.js";

/**
 * Fail-closed verification of a trusted validation-result/1 evidence graph.
 *
 * verify validationResult binding
 * → strict decode validation-result/1
 * → for every executed gate:
 *      verify gate.log ArtifactBinding
 *      strict-decode validation-gate-log/1
 *      gateId == expected gate.id
 *      logMeta.capturedSha256 agrees with decoded bounded streams
 * → only then trust validation evidence
 */
export function verifyTrustedValidationResultEvidence(input: {
  artifactStore: ArtifactStore;
  executionScopeKey: ExecutionScopeKey;
  validationResult: ArtifactBinding;
  label?: string;
}): ValidationResultArtifactV1 {
  const label = input.label ?? "validationResult";
  const bytes = input.artifactStore.verify({
    executionScopeKey: input.executionScopeKey,
    binding: input.validationResult,
  });

  let artifact: ValidationResultArtifactV1;
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    artifact = decodeValidationResultArtifactV1(JSON.parse(text), label);
  } catch (error) {
    if (error instanceof DecodeError) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: ${error.message}`,
      );
    }
    failBoundary(
      "orchestration_invariant_failed",
      `${label}: malformed validation-result payload`,
    );
  }

  for (const gate of artifact.gates) {
    if (gate.status === "not_run") {
      if (gate.log !== null || gate.logMeta !== null) {
        failBoundary(
          "orchestration_invariant_failed",
          `${label}: not_run gate ${gate.id} must not carry log binding`,
        );
      }
      continue;
    }
    if (gate.log === null || gate.logMeta === null) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: executed gate ${gate.id} missing log ArtifactBinding`,
      );
    }

    const logBytes = input.artifactStore.verify({
      executionScopeKey: input.executionScopeKey,
      binding: gate.log,
    });

    let log;
    try {
      log = decodeValidationGateLogBytes(
        logBytes,
        `${label}.gates[${gate.id}].log`,
      );
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          `${label}: gate ${gate.id} log decode failed: ${error.message}`,
        );
      }
      throw error;
    }

    if (log.gateId !== gate.id) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: gate-log gateId ${log.gateId} ≠ expected ${gate.id}`,
      );
    }

    // Recompute the same combined digest used at publish time.
    const combined = new TextEncoder().encode(
      `${log.stdout.text}\n${log.stderr.text}`,
    );
    const recomputed = sha256HexDigest(combined);
    if (recomputed !== gate.logMeta.capturedSha256) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: gate ${gate.id} logMeta.capturedSha256 disagrees with log payload`,
      );
    }

    // Outer logMeta must agree with decoded stream metadata fields
    // (compare versioned metadata to each other — not post-redaction text length).
    const expectedCaptured =
      log.stdout.capturedByteLength + log.stderr.capturedByteLength;
    const expectedObserved =
      log.stdout.observedByteLength + log.stderr.observedByteLength;
    const expectedTruncated = log.stdout.truncated || log.stderr.truncated;
    if (gate.logMeta.capturedByteLength !== expectedCaptured) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: gate ${gate.id} logMeta.capturedByteLength disagrees with stream metadata`,
      );
    }
    if (gate.logMeta.observedByteLength !== expectedObserved) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: gate ${gate.id} logMeta.observedByteLength disagrees with stream metadata`,
      );
    }
    if (gate.logMeta.truncated !== expectedTruncated) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label}: gate ${gate.id} logMeta.truncated disagrees with stream metadata`,
      );
    }
  }

  return artifact;
}
