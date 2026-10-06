import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import playwrightConfig from "../../playwright.config";
import {
  SAFARI_REQUIRED_CELLS,
  validateSafariExecutionRecord,
} from "../../safari-execution-record";
import { RC_SYNTHETIC_TOKEN_ENV } from "../browser-matrix/rc-stack";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");

const gate = readFileSync(
  join(repoRoot, "artifacts/rollout/safari-manual-gate.md"),
  "utf8",
);

const procedure = readFileSync(
  join(repoRoot, "artifacts/browser/safari-procedure.md"),
  "utf8",
);

const rcDigest = readFileSync(
  join(repoRoot, "artifacts/security/image-digest.txt"),
  "utf8",
).trim();

const executionRecordPath = join(
  repoRoot,
  "artifacts/browser/safari-execution.md",
);

function extractHandoffRecord(markdown: string): Record<string, unknown> {
  const match = /```json\n([\s\S]*?)\n```/.exec(markdown);
  if (match === null || match[1] === undefined) {
    throw new Error(
      "artifacts/rollout/safari-manual-gate.md must contain a JSON handoff fence.",
    );
  }
  return JSON.parse(match[1]) as Record<string, unknown>;
}

describe("T322 real-Safari external execution handoff", () => {
  it("binds the required Safari.app cells to the T297 digest, procedure, schema, and pending/closed status", () => {
    const record = extractHandoffRecord(gate);

    expect(record.schema_version).toBe("safari-manual-gate/1");
    expect(record.task).toBe("T322");
    expect(record.handoff_status).toBe("pending");
    expect(record.production_gate).toBe("closed");
    expect(record.procedure_ref).toBe("artifacts/browser/safari-procedure.md");
    expect(record.execution_record_ref).toBe(
      "artifacts/browser/safari-execution.md",
    );
    expect(record.validator).toBe(
      "web/safari-execution-record.ts#validateSafariExecutionRecord",
    );
    expect(record.rc_image_digest_ref).toBe(
      "artifacts/security/image-digest.txt",
    );
    expect(record.rc_image_digest).toBe(rcDigest);
    expect(record.webkit_substitute).toBe(false);
    expect(record.autonomous_execution).toBe(false);

    expect(record.required_cells).toEqual(
      SAFARI_REQUIRED_CELLS.map((cell) => ({
        product: cell.product,
        major_slot: cell.major_slot,
        host_kind: "macos | approved-provider",
        browser_name: "Safari | Apple Safari",
        os_name: "macOS",
        status: "pending",
      })),
    );

    expect(gate).toContain("FR-A11Y-011");
    expect(gate).toContain("research.md");
    expect(gate).toContain("§14");
    expect(gate).toContain("safari-execution/1");
    expect(gate).toContain("validateSafariExecutionRecord");
    expect(gate).toContain("Safari.app");
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.localization);
    expect(gate).toContain("LEWO_RC_ORIGIN");
    expect(gate).toContain("LEWO_RC_WEBSERVER_COMMAND");
    expect(gate).toContain("LEWO_SAFARI_HOST_KIND");
    expect(gate).toContain("LEWO_SAFARI_PROVIDER_NAME");
    expect(gate).toMatch(/\bpending\b/);
    expect(gate).toMatch(/\bclosed\b/);
  });

  it("does not synthesize Safari execution evidence or treat Playwright WebKit as a substitute", () => {
    expect(gate).not.toMatch(/"schema_version": "safari-execution\/1"/);
    expect(gate).not.toContain("playwright.safari.rc.config.ts");
    expect(gate).not.toContain("tests/browser-matrix/safari-rc.spec.ts");
    expect(gate).toContain("Playwright WebKit");
    expect(gate).toContain("supporting automation only");
    expect(gate).toContain("MUST NOT");
    expect(gate).toContain("substitute");
    expect(gate).toContain("guided_server");

    const webkit = playwrightConfig.projects?.find(
      (project) => project.name === "webkit",
    );
    expect(webkit?.metadata).toEqual({
      evidenceRole: "supporting-automation-only",
    });

    if (!existsSync(executionRecordPath)) {
      expect(extractHandoffRecord(gate).handoff_status).toBe("pending");
      expect(extractHandoffRecord(gate).production_gate).toBe("closed");
      return;
    }

    const executionMarkdown = readFileSync(executionRecordPath, "utf8");
    const match = /```json\n([\s\S]*?)\n```/.exec(executionMarkdown);
    expect(match).not.toBeNull();
    const executionRecord = JSON.parse(match?.[1] ?? "null") as Record<
      string,
      unknown
    >;
    expect(executionRecord.schema_version).toBe("safari-execution/1");
    expect(executionRecord.rc_image_digest).toBe(rcDigest);
    expect(
      validateSafariExecutionRecord(executionRecord, procedure),
    ).toEqual({ valid: true });
  });
});
