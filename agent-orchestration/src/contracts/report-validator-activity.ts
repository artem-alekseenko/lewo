import type { WorkflowFailureCode } from "./enums.js";
import type { ValidatedImplementationReport } from "./validation.js";
import type { ValidatedReviewResult } from "./review.js";
import type { ImplementationReportProtocolDiagnostic } from "./implementation-report-protocol.js";
import type { ReviewerRenderProtocolDiagnostic } from "./reviewer-protocol.js";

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
      /**
       * TA024: present only for `implementation_report_invalid`.
       * Metadata only — no raw report payload. Pre-TA024 `{ kind, code }` remains valid.
       */
      protocolDiagnostic?: ImplementationReportProtocolDiagnostic;
    };

/**
 * TA023: `review_result_invalid` MAY carry optional bounded `protocolDiagnostic`.
 * Pre-TA023 Event History values `{ kind: "rejected", code }` remain valid.
 */
export type ValidateReviewResultActivityResult =
  | {
      kind: "validated";
      review: ValidatedReviewResult;
    }
  | {
      kind: "rejected";
      code: WorkflowFailureCode;
      protocolDiagnostic?: ReviewerRenderProtocolDiagnostic;
    };
