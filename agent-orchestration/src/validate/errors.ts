import type { WorkflowFailureCode } from "../contracts/enums.js";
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
 * Typed validation rejection at the report-validator trust boundary.
 * One rejection carries exactly one closed WorkflowFailureCode.
 *
 * When `code === "review_result_invalid"`, `reviewProtocol` carries the
 * branch-exact classification + candidate bytes for bounded diagnostics.
 */
export class ReportValidationRejection extends Error {
  override readonly name = "ReportValidationRejection";
  readonly code: WorkflowFailureCode;
  readonly reviewProtocol?: ReviewProtocolRejectionAuthority;

  constructor(
    code: WorkflowFailureCode,
    message: string,
    reviewProtocol?: ReviewProtocolRejectionAuthority,
  ) {
    super(message);
    this.code = code;
    if (reviewProtocol !== undefined) {
      this.reviewProtocol = reviewProtocol;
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
    failureClass: input.failureClass,
    categories: [...input.categories],
    reviewBytes: input.reviewBytes,
  });
}
