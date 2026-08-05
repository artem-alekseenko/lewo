import type { WorkflowFailureCode } from "./enums.js";
import type { ValidatedImplementationReport } from "./validation.js";
import type { ValidatedReviewResult } from "./review.js";

/**
 * Typed successful Activity outcomes for report-validator Activities.
 * Deterministic pure `ReportValidationRejection` is converted at the Temporal
 * Activity boundary so Workflow can branch without Temporal infra retries.
 */
export type ValidateImplementationReportActivityResult =
  | {
      kind: "validated";
      implementation: ValidatedImplementationReport;
    }
  | {
      kind: "rejected";
      code: WorkflowFailureCode;
    };

export type ValidateReviewResultActivityResult =
  | {
      kind: "validated";
      review: ValidatedReviewResult;
    }
  | {
      kind: "rejected";
      code: WorkflowFailureCode;
    };
