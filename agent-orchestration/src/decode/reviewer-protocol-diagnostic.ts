/**
 * Pure decode of bounded reviewer render-protocol diagnostics (TA023).
 * Workflow-safe — no filesystem imports.
 */

import type {
  ReviewProtocolDecoderCategory,
  ReviewProtocolFailureClass,
  ReviewerRenderProtocolDiagnostic,
} from "../contracts/reviewer-protocol.js";
import {
  REVIEW_PROTOCOL_DECODER_CATEGORIES,
  REVIEW_PROTOCOL_FAILURE_CLASSES,
} from "../contracts/reviewer-protocol.js";
import { assertExactKeys, assertObject, failDecode } from "./errors.js";

export function decodeReviewerRenderProtocolDiagnostic(
  value: unknown,
  label = "ReviewerRenderProtocolDiagnostic",
): ReviewerRenderProtocolDiagnostic {
  assertObject(value, label);
  assertExactKeys(
    value,
    [
      "schemaVersion",
      "logicalReviewAttempt",
      "renderAttempt",
      "protocolFailureClass",
      "reviewByteLength",
      "reviewSha256Hex",
      "decoderCategories",
    ],
    label,
  );
  if (value.schemaVersion !== "reviewer-render-protocol-diagnostic/1") {
    failDecode(`${label}.schemaVersion: unsupported`);
  }
  if (
    typeof value.logicalReviewAttempt !== "number" ||
    !Number.isInteger(value.logicalReviewAttempt) ||
    value.logicalReviewAttempt < 0
  ) {
    failDecode(`${label}.logicalReviewAttempt: invalid`);
  }
  if (
    typeof value.renderAttempt !== "number" ||
    !Number.isInteger(value.renderAttempt) ||
    value.renderAttempt < 0
  ) {
    failDecode(`${label}.renderAttempt: invalid`);
  }
  if (
    typeof value.protocolFailureClass !== "string" ||
    !(REVIEW_PROTOCOL_FAILURE_CLASSES as readonly string[]).includes(
      value.protocolFailureClass,
    )
  ) {
    failDecode(`${label}.protocolFailureClass: invalid`);
  }
  if (
    !(
      value.reviewByteLength === null ||
      (typeof value.reviewByteLength === "number" &&
        Number.isInteger(value.reviewByteLength) &&
        value.reviewByteLength >= 0)
    )
  ) {
    failDecode(`${label}.reviewByteLength: invalid`);
  }
  if (
    !(
      value.reviewSha256Hex === null ||
      (typeof value.reviewSha256Hex === "string" &&
        /^[0-9a-f]{64}$/.test(value.reviewSha256Hex))
    )
  ) {
    failDecode(`${label}.reviewSha256Hex: invalid`);
  }
  if (!Array.isArray(value.decoderCategories)) {
    failDecode(`${label}.decoderCategories: invalid`);
  }
  const categories: ReviewProtocolDecoderCategory[] = [];
  for (let i = 0; i < value.decoderCategories.length; i += 1) {
    const cat = value.decoderCategories[i];
    if (
      typeof cat !== "string" ||
      !(REVIEW_PROTOCOL_DECODER_CATEGORIES as readonly string[]).includes(cat)
    ) {
      failDecode(`${label}.decoderCategories[${i}]: invalid`);
    }
    categories.push(cat as ReviewProtocolDecoderCategory);
  }
  if (value.protocolFailureClass === "malformed_json" && categories.length > 0) {
    failDecode(`${label}.decoderCategories: must be empty for malformed_json`);
  }
  return {
    schemaVersion: "reviewer-render-protocol-diagnostic/1",
    logicalReviewAttempt: value.logicalReviewAttempt,
    renderAttempt: value.renderAttempt,
    protocolFailureClass:
      value.protocolFailureClass as ReviewProtocolFailureClass,
    reviewByteLength: value.reviewByteLength,
    reviewSha256Hex: value.reviewSha256Hex,
    decoderCategories: categories,
  };
}
