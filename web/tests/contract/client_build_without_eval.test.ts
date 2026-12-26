// @vitest-environment node
/** FR-006: the built client checks contracts without compiling code in the browser. */
import { join } from "node:path";
import { build, type Rolldown } from "vite";
import { describe, expect, it } from "vitest";

const WEB_ROOT = join(import.meta.dirname, "../..");

type BuiltFile = { fileName: string; code: string; moduleIds: string[] };

async function buildClientInMemory(): Promise<BuiltFile[]> {
  const result = await build({
    root: WEB_ROOT,
    configFile: join(WEB_ROOT, "vite.config.ts"),
    logLevel: "silent",
    build: { write: false },
  });
  const outputs = (
    Array.isArray(result) ? result : [result]
  ) as Rolldown.RolldownOutput[];
  return outputs.flatMap((output) =>
    output.output.flatMap((file): BuiltFile[] => {
      if (file.type === "chunk") {
        return [
          {
            fileName: file.fileName,
            code: file.code,
            moduleIds: file.moduleIds,
          },
        ];
      }
      if (file.fileName.endsWith(".js")) {
        const code =
          typeof file.source === "string"
            ? file.source
            : new TextDecoder().decode(file.source);
        return [{ fileName: file.fileName, code, moduleIds: [] }];
      }
      return [];
    }),
  );
}

describe("built client JavaScript", () => {
  it("contains neither Function(...) nor eval and no AJV compiler", async () => {
    const files = await buildClientInMemory();
    expect(files.some((file) => file.moduleIds.length > 0)).toBe(true);

    for (const file of files) {
      expect(file.code, file.fileName).not.toMatch(/\bFunction\s*\(/);
      expect(file.code, file.fileName).not.toMatch(/\beval\s*\(/);
      for (const id of file.moduleIds) {
        expect(id, file.fileName).not.toMatch(
          /loadSchemas\.ts|schemaRegistration\.ts|ajv\/dist\/(2020|core|ajv)\.js|ajv-formats\/dist\/index\.js/,
        );
      }
    }
  }, 120_000);
});
