import { afterEach, describe, expect, it, vi } from "vitest";
import { isolatedDraftDocuments } from "@/features/account/isolated_draft_documents";

const TEST_DRAFT_MARKER =
  "Non-production test draft, not an approved production legal text.";

const TERMS_VERSION = "test-draft-terms-1";
const PRIVACY_VERSION = "test-draft-privacy-1";

function useDocumentOrigin(context?: string, projectId?: string): void {
  vi.unstubAllEnvs();
  if (context !== undefined) {
    vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", context);
  }
  if (projectId !== undefined) {
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", projectId);
  }
}

function exposedText(): string {
  return isolatedDraftDocuments()
    .map((document) => `${document.version}\n${document.source}\n${document.text}`)
    .join("\n");
}

describe("approved-as-test-only draft documents", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("isolated build exposes both marked draft texts", () => {
    useDocumentOrigin("lewo-test", "lewo-test");
    const documents = isolatedDraftDocuments();
    expect(documents.map((document) => document.version)).toEqual([
      TERMS_VERSION,
      PRIVACY_VERSION,
    ]);
    expect(documents.map((document) => document.purpose)).toEqual([
      "terms",
      "privacy",
    ]);
    expect(documents.map((document) => document.digest)).toEqual([
      "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
    ]);
    expect(documents.map((document) => document.source)).toEqual([
      "https://test.lewo.app/legal/terms",
      "https://test.lewo.app/legal/privacy",
    ]);
    for (const document of documents) {
      expect(document.locale).toBe("en");
      expect(document.text.startsWith(TEST_DRAFT_MARKER)).toBe(true);
      expect(document.text).toContain(document.version);
      expect(document.source.startsWith("https://test.lewo.app/legal/")).toBe(true);
    }
  });

  it("production_configuration_exposes_no_draft_document", () => {
    const productionConfigurations: ReadonlyArray<readonly [string?, string?]> = [
      [undefined, undefined],
      ["lewo-prod", "lewo-prod"],
      [undefined, "lewo-test"],
      ["lewo-prod", undefined],
    ];
    for (const [context, projectId] of productionConfigurations) {
      useDocumentOrigin(context, projectId);
      expect(isolatedDraftDocuments()).toEqual([]);
      const text = exposedText();
      expect(text).not.toContain(TEST_DRAFT_MARKER);
      expect(text).not.toContain(TERMS_VERSION);
      expect(text).not.toContain(PRIVACY_VERSION);
      expect(text).not.toContain("test.lewo.app");
    }
  });

  it("mismatched pair exposes no draft document", () => {
    useDocumentOrigin("lewo-test", "lewo-prod");
    expect(isolatedDraftDocuments()).toEqual([]);
    expect(exposedText()).not.toContain(TERMS_VERSION);
    expect(exposedText()).not.toContain(PRIVACY_VERSION);

    useDocumentOrigin("LEWO-TEST", "lewo-test");
    expect(isolatedDraftDocuments()).toEqual([]);
  });
});
