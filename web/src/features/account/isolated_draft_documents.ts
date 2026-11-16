/**
 * Client gate for the approved-as-test-only draft texts.
 *
 * Only the inlined isolated Vite pair receives the documents. Production and
 * every other pair receive none.
 */
import { isIsolatedDocumentBuild } from "./policy_client";
import {
  ISOLATED_DRAFT_DOCUMENT_RECORDS,
  type IsolatedDraftDocument,
} from "./isolated_draft_document_records";

export { ISOLATED_TEST_DRAFT_MARKER } from "./isolated_draft_document_records";
export type { IsolatedDraftDocument } from "./isolated_draft_document_records";

/**
 * Draft documents for the current inlined Vite pair.
 * Production and every other pair receive none.
 */
export function isolatedDraftDocuments(): readonly IsolatedDraftDocument[] {
  if (!isIsolatedDocumentBuild()) {
    return [];
  }
  return ISOLATED_DRAFT_DOCUMENT_RECORDS;
}
