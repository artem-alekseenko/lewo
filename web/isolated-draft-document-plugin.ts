/**
 * Emits the T005 draft documents as static HTML under /legal/.
 *
 * Pages are emitted only for a Vite build whose resolved env pair is exactly
 * VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT=lewo-test and
 * VITE_FIREBASE_PROJECT_ID=lewo-test. A production build and every mismatched
 * pair emit no /legal/ test pages. The pair is read from Vite's resolved env,
 * not from import.meta.env inside the config bundle.
 */
import type { Plugin } from "vite";
import {
  ISOLATED_DRAFT_DOCUMENT_RECORDS,
  ISOLATED_TEST_DRAFT_MARKER,
  type IsolatedDraftDocument,
} from "./src/features/account/isolated_draft_document_records";

const ISOLATED_DOCUMENT_ORIGIN_CONTEXT = "lewo-test";
const ISOLATED_FIREBASE_PROJECT_ID = "lewo-test";
const TEST_LEGAL_ORIGIN = "https://test.lewo.app";
const LEGAL_PATH = /^\/legal\/([a-zA-Z0-9][a-zA-Z0-9/_.-]*)$/;

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

function legalIndexHtmlFileName(source: string): string {
  let url: URL;
  try {
    url = new URL(source);
  } catch {
    throw new Error("isolated draft document source is not a URL");
  }
  if (
    url.origin !== TEST_LEGAL_ORIGIN ||
    url.username !== "" ||
    url.password !== "" ||
    url.port !== "" ||
    url.search !== "" ||
    url.hash !== ""
  ) {
    throw new Error("isolated draft document source is not the test legal origin");
  }
  const relative = LEGAL_PATH.exec(url.pathname)?.[1];
  if (
    relative === undefined ||
    relative.split("/").some((part) => part.length === 0 || part === "." || part === "..")
  ) {
    throw new Error("isolated draft document path is not under /legal/");
  }
  return `legal/${relative}/index.html`;
}

function renderDraftPage(document: IsolatedDraftDocument): string {
  if (document.locale !== "en") {
    throw new Error("isolated draft document locale is not en");
  }
  const marker = escapeHtml(ISOLATED_TEST_DRAFT_MARKER);
  const version = escapeHtml(document.version);
  const text = escapeHtml(document.text);
  return [
    "<!DOCTYPE html>",
    '<html lang="en">',
    "<head>",
    '<meta charset="utf-8">',
    `<title>${marker} ${version}</title>`,
    "</head>",
    "<body>",
    "<main>",
    `<p>${marker}</p>`,
    `<pre>${text}</pre>`,
    "</main>",
    "</body>",
    "</html>",
    "",
  ].join("\n");
}

export function isolatedDraftDocumentPlugin(): Plugin {
  let emitDraftPages = false;
  return {
    name: "isolated-draft-document",
    apply: "build",
    configResolved(config) {
      emitDraftPages =
        config.env.VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT ===
          ISOLATED_DOCUMENT_ORIGIN_CONTEXT &&
        config.env.VITE_FIREBASE_PROJECT_ID === ISOLATED_FIREBASE_PROJECT_ID;
    },
    generateBundle() {
      if (!emitDraftPages) {
        return;
      }
      if (ISOLATED_DRAFT_DOCUMENT_RECORDS.length === 0) {
        this.error("isolated draft document records are empty");
        return;
      }
      const emitted = new Set<string>();
      for (const document of ISOLATED_DRAFT_DOCUMENT_RECORDS) {
        let fileName: string;
        let source: string;
        try {
          fileName = legalIndexHtmlFileName(document.source);
          source = renderDraftPage(document);
        } catch (error) {
          this.error(
            error instanceof Error
              ? error.message
              : "isolated draft document source was rejected",
          );
          return;
        }
        if (emitted.has(fileName)) {
          this.error("isolated draft documents share a legal path");
          return;
        }
        emitted.add(fileName);
        this.emitFile({
          type: "asset",
          fileName,
          source,
        });
      }
    },
  };
}
