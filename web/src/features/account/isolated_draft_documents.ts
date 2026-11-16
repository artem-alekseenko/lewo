/**
 * Synthetic approved-as-test-only draft texts.
 *
 * Versions, digests, and sources match the isolated fixture pair. The text
 * is not copied from unpublished legal drafts and is not production approval.
 * Only the inlined isolated Vite pair receives the documents.
 */
import { isIsolatedDocumentBuild } from "./policy_client";

export const ISOLATED_TEST_DRAFT_MARKER =
  "Non-production test draft, not an approved production legal text.";

export type IsolatedDraftDocument = {
  purpose: "terms" | "privacy";
  version: string;
  digest: string;
  locale: "en";
  source: string;
  text: string;
};

const TERMS_VERSION = "test-draft-terms-1";
const PRIVACY_VERSION = "test-draft-privacy-1";

function draftText(version: string, body: string): string {
  return `${ISOLATED_TEST_DRAFT_MARKER}\n${version}\n${body}`;
}

const ISOLATED_DRAFT_DOCUMENTS: readonly IsolatedDraftDocument[] = [
  {
    purpose: "terms",
    version: TERMS_VERSION,
    digest: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    locale: "en",
    source: "https://test.lewo.app/legal/terms",
    text: draftText(
      TERMS_VERSION,
      "Synthetic approved-as-test-only terms text for the isolated lewo-test build. This text does not set terms of service and is not production legal approval.",
    ),
  },
  {
    purpose: "privacy",
    version: PRIVACY_VERSION,
    digest: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
    locale: "en",
    source: "https://test.lewo.app/legal/privacy",
    text: draftText(
      PRIVACY_VERSION,
      "Synthetic approved-as-test-only privacy text for the isolated lewo-test build. This text does not describe data processing and is not production legal approval.",
    ),
  },
];

/**
 * Draft documents for the current inlined Vite pair.
 * Production and every other pair receive none.
 */
export function isolatedDraftDocuments(): readonly IsolatedDraftDocument[] {
  if (!isIsolatedDocumentBuild()) {
    return [];
  }
  return ISOLATED_DRAFT_DOCUMENTS;
}
