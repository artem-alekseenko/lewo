import type { WorkflowFailureCode } from "../contracts/enums.js";
import type {
  ImplementationReportProtocolDecoderCategory,
  ImplementationReportProtocolFailureClass,
} from "../contracts/implementation-report-protocol.js";
import type {
  ReviewProtocolDecoderCategory,
  ReviewProtocolFailureClass,
} from "../contracts/reviewer-protocol.js";

/**
 * Exact closed classification for a `review_result_invalid` rejection,
 * generated at the validation branch (never inferred from free-form messages).
 * Carries the same candidate bytes that were evaluated.
 */
export interface ReviewProtocolRejectionAuthority {
  failureClass: ReviewProtocolFailureClass;
  categories: readonly ReviewProtocolDecoderCategory[];
  reviewBytes: Uint8Array;
}

/**
 * Exact closed classification for an `implementation_report_invalid` rejection
 * (TA024). Carries the same already-verified report bytes that were evaluated.
 */
export interface ImplementationProtocolRejectionAuthority {
  failureClass: ImplementationReportProtocolFailureClass;
  categories: readonly ImplementationReportProtocolDecoderCategory[];
  reportBytes: Uint8Array;
}

/**
 * Typed validation rejection at the report-validator trust boundary.
 * One rejection carries exactly one closed WorkflowFailureCode.
 *
 * When `code === "review_result_invalid"`, `reviewProtocol` carries the
 * branch-exact classification + candidate bytes for bounded diagnostics.
 * When `code === "implementation_report_invalid"`, `implementationProtocol`
 * carries the branch-exact classification + already-verified report bytes
 * (no second artifact read; no durable raw-payload copy).
 */
export class ReportValidationRejection extends Error {
  override readonly name = "ReportValidationRejection";
  readonly code: WorkflowFailureCode;
  readonly reviewProtocol?: ReviewProtocolRejectionAuthority;
  readonly implementationProtocol?: ImplementationProtocolRejectionAuthority;

  constructor(
    code: WorkflowFailureCode,
    message: string,
    protocol?:
      | { kind: "review"; authority: ReviewProtocolRejectionAuthority }
      | {
          kind: "implementation";
          authority: ImplementationProtocolRejectionAuthority;
        },
  ) {
    super(message);
    this.code = code;
    if (protocol?.kind === "review") {
      this.reviewProtocol = protocol.authority;
    } else if (protocol?.kind === "implementation") {
      this.implementationProtocol = protocol.authority;
    }
  }
}

export function rejectValidation(
  code: WorkflowFailureCode,
  message: string,
): never {
  throw new ReportValidationRejection(code, message);
}

/** Reject a review-result protocol failure with branch-exact classification. */
export function rejectReviewResultProtocol(input: {
  reviewBytes: Uint8Array;
  failureClass: ReviewProtocolFailureClass;
  categories: readonly ReviewProtocolDecoderCategory[];
  message: string;
}): never {
  throw new ReportValidationRejection("review_result_invalid", input.message, {
    kind: "review",
    authority: {
      failureClass: input.failureClass,
      categories: [...input.categories],
      reviewBytes: input.reviewBytes,
    },
  });
}

/** Reject an implementation-report protocol failure with branch-exact classification. */
export function rejectImplementationReportProtocol(input: {
  reportBytes: Uint8Array;
  failureClass: ImplementationReportProtocolFailureClass;
  categories: readonly ImplementationReportProtocolDecoderCategory[];
  message: string;
}): never {
  throw new ReportValidationRejection(
    "implementation_report_invalid",
    input.message,
    {
      kind: "implementation",
      authority: {
        failureClass: input.failureClass,
        categories: [...input.categories],
        reportBytes: input.reportBytes,
      },
    },
  );
}
