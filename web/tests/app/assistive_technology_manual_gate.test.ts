import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import playwrightConfig from "../../playwright.config";
import {
  ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS,
  validateAssistiveTechnologyExecutionRecord,
} from "../../assistive-technology-execution-record";
import { RC_SYNTHETIC_TOKEN_ENV } from "../browser-matrix/rc-stack";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");

const gate = readFileSync(
  join(repoRoot, "artifacts/rollout/assistive-technology-manual-gate.md"),
  "utf8",
);

const procedure = readFileSync(
  join(repoRoot, "artifacts/browser/assistive-technology-procedure.md"),
  "utf8",
);

const rcDigest = readFileSync(
  join(repoRoot, "artifacts/security/image-digest.txt"),
  "utf8",
).trim();

const executionRecordPath = join(
  repoRoot,
  "artifacts/browser/assistive-technology-execution.md",
);

function extractHandoffRecord(markdown: string): Record<string, unknown> {
  const match = /```json\n([\s\S]*?)\n```/.exec(markdown);
  if (match === null || match[1] === undefined) {
    throw new Error(
      "artifacts/rollout/assistive-technology-manual-gate.md must contain a JSON handoff fence.",
    );
  }
  return JSON.parse(match[1]) as Record<string, unknown>;
}

function expectedHandoffCell(
  cell: (typeof ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS)[number],
): Record<string, string> {
  switch (cell.cell_id) {
    case "nvda-chrome-windows":
      return {
        cell_id: cell.cell_id,
        at_product: cell.at_product,
        at_name: "NVDA",
        browser_product: cell.browser_product,
        browser_name: "Google Chrome",
        os_name: "Windows",
        host_kind: "windows | approved-provider",
        status: "pending",
      };
    case "nvda-firefox-windows":
      return {
        cell_id: cell.cell_id,
        at_product: cell.at_product,
        at_name: "NVDA",
        browser_product: cell.browser_product,
        browser_name: "Mozilla Firefox",
        os_name: "Windows",
        host_kind: "windows | approved-provider",
        status: "pending",
      };
    case "narrator-edge-windows":
      return {
        cell_id: cell.cell_id,
        at_product: cell.at_product,
        at_name: "Narrator | Microsoft Narrator",
        browser_product: cell.browser_product,
        browser_name: "Microsoft Edge",
        os_name: "Windows",
        host_kind: "windows | approved-provider",
        status: "pending",
      };
    case "voiceover-safari-macos":
      return {
        cell_id: cell.cell_id,
        at_product: cell.at_product,
        at_name: "VoiceOver | macOS VoiceOver",
        browser_product: cell.browser_product,
        browser_name: "Safari | Apple Safari",
        os_name: "macOS",
        host_kind: "macos | approved-provider",
        status: "pending",
      };
  }
}

describe("T323 assistive-technology external execution handoff", () => {
  it("binds the required Windows/macOS screen-reader cells to the T297 digest, procedure, schema, and pending/closed status", () => {
    const record = extractHandoffRecord(gate);

    expect(record.schema_version).toBe("assistive-technology-manual-gate/1");
    expect(record.task).toBe("T323");
    expect(record.handoff_status).toBe("pending");
    expect(record.production_gate).toBe("closed");
    expect(record.procedure_ref).toBe(
      "artifacts/browser/assistive-technology-procedure.md",
    );
    expect(record.execution_record_ref).toBe(
      "artifacts/browser/assistive-technology-execution.md",
    );
    expect(record.validator).toBe(
      "web/assistive-technology-execution-record.ts#validateAssistiveTechnologyExecutionRecord",
    );
    expect(record.rc_image_digest_ref).toBe(
      "artifacts/security/image-digest.txt",
    );
    expect(record.rc_image_digest).toBe(rcDigest);
    expect(record.playwright_substitute).toBe(false);
    expect(record.axe_core_substitute).toBe(false);
    expect(record.autonomous_execution).toBe(false);

    expect(record.required_cells).toEqual(
      ASSISTIVE_TECHNOLOGY_REQUIRED_CELLS.map(expectedHandoffCell),
    );

    expect(gate).toContain("FR-A11Y-002");
    expect(gate).toContain("FR-A11Y-003");
    expect(gate).toContain("FR-A11Y-004");
    expect(gate).toContain("FR-A11Y-005");
    expect(gate).toContain("AC-US5-002");
    expect(gate).toContain("quickstart.md");
    expect(gate).toContain("§9");
    expect(gate).toContain("assistive-technology-execution/1");
    expect(gate).toContain("validateAssistiveTechnologyExecutionRecord");
    expect(gate).toContain("NVDA");
    expect(gate).toContain("Narrator");
    expect(gate).toContain("VoiceOver");
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.guided);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.compact);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.safeFallback);
    expect(gate).toContain(RC_SYNTHETIC_TOKEN_ENV.localization);
    expect(gate).toContain("LEWO_RC_ORIGIN");
    expect(gate).toContain("LEWO_RC_WEBSERVER_COMMAND");
    expect(gate).toMatch(/\bpending\b/);
    expect(gate).toMatch(/\bclosed\b/);
  });

  it("does not synthesize AT execution evidence or treat Playwright or axe-core as a substitute", () => {
    expect(gate).not.toMatch(
      /"schema_version": "assistive-technology-execution\/1"/,
    );
    expect(gate).not.toContain("playwright.assistive-technology.rc.config.ts");
    expect(gate).not.toContain(
      "tests/browser-matrix/assistive-technology-rc.spec.ts",
    );
    expect(gate).toContain("Playwright");
    expect(gate).toContain("axe-core");
    expect(gate).toContain("supporting");
    expect(gate).toContain("MUST NOT");
    expect(gate).toContain("substitute");
    expect(gate).toContain("guided_server");
    expect(gate).toContain("There is no Playwright Path A");

    const names = (playwrightConfig.projects ?? []).map(
      (project) => project.name,
    );
    expect(names).toEqual(["chromium", "firefox", "webkit"]);
    expect(names).not.toEqual(
      expect.arrayContaining([
        "nvda-chrome-windows",
        "nvda-firefox-windows",
        "narrator-edge-windows",
        "voiceover-safari-macos",
      ]),
    );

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
    expect(executionRecord.schema_version).toBe(
      "assistive-technology-execution/1",
    );
    expect(executionRecord.rc_image_digest).toBe(rcDigest);
    expect(
      validateAssistiveTechnologyExecutionRecord(executionRecord, procedure),
    ).toEqual({ valid: true });
  });
});
