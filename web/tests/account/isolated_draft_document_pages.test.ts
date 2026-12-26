/**
 * Isolated Vite builds emit the T005 draft documents under /legal/.
 * A production build and a mismatched Vite pair emit no /legal/ test pages.
 */
import { readFileSync } from "node:fs";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { build } from "vite";

const webRoot = join(dirname(fileURLToPath(import.meta.url)), "../..");
const MARKER =
  "Non-production test draft, not an approved production legal text.";
const TERMS_VERSION = "test-draft-terms-1";
const PRIVACY_VERSION = "test-draft-privacy-1";
const TEXT_EXTENSIONS = new Set([
  "css",
  "html",
  "js",
  "json",
  "svg",
  "txt",
  "webmanifest",
]);

const ENV_KEYS = [
  "VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT",
  "VITE_FIREBASE_PROJECT_ID",
] as const;

const created: string[] = [];

afterEach(async () => {
  await Promise.all(
    created.splice(0).map((dir) => rm(dir, { recursive: true, force: true })),
  );
});

async function withDocumentEnv(
  values: Partial<Record<(typeof ENV_KEYS)[number], string>>,
  run: () => Promise<void>,
): Promise<void> {
  const previous = new Map<string, string | undefined>();
  for (const key of ENV_KEYS) {
    previous.set(key, process.env[key]);
    const value = values[key];
    if (value === undefined) {
      delete process.env[key];
    } else {
      process.env[key] = value;
    }
  }
  try {
    await run();
  } finally {
    for (const [key, value] of previous) {
      if (value === undefined) {
        delete process.env[key];
      } else {
        process.env[key] = value;
      }
    }
  }
}

async function viteBuild(): Promise<string> {
  const outDir = await mkdtemp(join(tmpdir(), "lewo-legal-"));
  created.push(outDir);
  await build({
    configFile: join(webRoot, "vite.config.ts"),
    root: webRoot,
    logLevel: "error",
    build: {
      outDir,
      emptyOutDir: true,
    },
  });
  return outDir;
}

async function relativeFiles(outDir: string): Promise<string[]> {
  const files: string[] = [];
  async function walk(dir: string): Promise<void> {
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) {
        await walk(path);
      } else if (entry.isFile()) {
        files.push(relative(outDir, path).split("\\").join("/"));
      }
    }
  }
  await walk(outDir);
  return files;
}

function legalPages(files: readonly string[]): string[] {
  return files.filter((file) => file === "legal" || file.startsWith("legal/"));
}

async function textOutput(outDir: string, files: readonly string[]): Promise<string> {
  const textFiles = files.filter((file) => {
    const extension = file.split(".").pop() ?? "";
    return TEXT_EXTENSIONS.has(extension);
  });
  const contents = await Promise.all(
    textFiles.map((file) => readFile(join(outDir, file), "utf8")),
  );
  return contents.join("\n");
}

describe("isolated draft document pages", () => {
  it("registers the draft document plugin on the Vite config", () => {
    const source = readFileSync(join(webRoot, "vite.config.ts"), "utf8");
    expect(source).toContain("isolatedDraftDocumentPlugin");
    expect(source).toMatch(
      /plugins:\s*\[\s*vue\(\),\s*contractValidatorsPlugin\(\),\s*hashedStaticShellServiceWorkerPlugin\(\),\s*isolatedDraftDocumentPlugin\(\),?\s*\]/,
    );
  });

  it("production build emits no /legal/ test pages", async () => {
    await withDocumentEnv({}, async () => {
      const outDir = await viteBuild();
      const files = await relativeFiles(outDir);
      expect(legalPages(files)).toEqual([]);
      const text = await textOutput(outDir, files);
      expect(text).not.toContain(TERMS_VERSION);
      expect(text).not.toContain(PRIVACY_VERSION);
    });
  }, 180_000);

  it("mismatched pair emits no /legal/ test pages", async () => {
    await withDocumentEnv(
      {
        VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT: "lewo-test",
        VITE_FIREBASE_PROJECT_ID: "lewo-prod",
      },
      async () => {
        const outDir = await viteBuild();
        expect(legalPages(await relativeFiles(outDir))).toEqual([]);
      },
    );
  }, 180_000);

  it("isolated build emits both draft pages under /legal/", async () => {
    await withDocumentEnv(
      {
        VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT: "lewo-test",
        VITE_FIREBASE_PROJECT_ID: "lewo-test",
      },
      async () => {
        const outDir = await viteBuild();
        const files = await relativeFiles(outDir);
        expect(legalPages(files).sort()).toEqual([
          "legal/privacy/index.html",
          "legal/terms/index.html",
        ]);
        const terms = await readFile(join(outDir, "legal/terms/index.html"), "utf8");
        const privacy = await readFile(join(outDir, "legal/privacy/index.html"), "utf8");
        for (const page of [terms, privacy]) {
          expect(page.startsWith("<!DOCTYPE html>")).toBe(true);
          expect(page).toContain('lang="en"');
          expect(page).toContain("<main>");
          expect(page).toContain(`<p>${MARKER}</p>`);
        }
        expect(terms).toContain(TERMS_VERSION);
        expect(terms).toContain("Synthetic approved-as-test-only terms text");
        expect(terms).not.toContain(PRIVACY_VERSION);
        expect(privacy).toContain(PRIVACY_VERSION);
        expect(privacy).toContain("Synthetic approved-as-test-only privacy text");
        expect(privacy).not.toContain(TERMS_VERSION);
      },
    );
  }, 180_000);
});
