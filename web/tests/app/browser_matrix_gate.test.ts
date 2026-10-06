import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { validateAssistiveTechnologyExecutionRecord } from "../../assistive-technology-execution-record";
import { validateChromeEdgeExecutionRecord } from "../../chrome-edge-execution-record";
import { validateFirefoxExecutionRecord } from "../../firefox-execution-record";
import playwrightConfig from "../../playwright.config";
import { validateSafariExecutionRecord } from "../../safari-execution-record";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "../../..");

const gate = readFileSync(
  join(repoRoot, "artifacts/rollout/browser-matrix-gate.md"),
  "utf8",
);

const rcDigest = readFileSync(
  join(repoRoot, "artifacts/security/image-digest.txt"),
  "utf8",
).trim();

const chromeEdgeProcedure = readFileSync(
  join(repoRoot, "artifacts/browser/chrome-edge-procedure.md"),
  "utf8",
);

const firefoxProcedure = readFileSync(
  join(repoRoot, "artifacts/browser/firefox-procedure.md"),
  "utf8",
);

const safariProcedure = readFileSync(
  join(repoRoot, "artifacts/browser/safari-procedure.md"),
  "utf8",
);

const assistiveTechnologyProcedure = readFileSync(
  join(repoRoot, "artifacts/browser/assistive-technology-procedure.md"),
  "utf8",
);

const safariHandoff = readFileSync(
  join(repoRoot, "artifacts/rollout/safari-manual-gate.md"),
  "utf8",
);

const assistiveTechnologyHandoff = readFileSync(
  join(repoRoot, "artifacts/rollout/assistive-technology-manual-gate.md"),
  "utf8",
);

function extractJsonFence(markdown: string, label: string): Record<string, unknown> {
  const match = /```json\n([\s\S]*?)\n```/.exec(markdown);
  if (match === null || match[1] === undefined) {
    throw new Error(`${label} must contain a JSON fence.`);
  }
  return JSON.parse(match[1]) as Record<string, unknown>;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function cellResults(record: Record<string, unknown>): string[] {
  const cells = record.cells;
  if (!Array.isArray(cells)) {
    return [];
  }
  return cells.map((cell) =>
    isRecord(cell) && typeof cell.result === "string" ? cell.result : "missing",
  );
}

function cellDigests(record: Record<string, unknown>): string[] {
  const cells = record.cells;
  if (!Array.isArray(cells)) {
    return [];
  }
  return cells.map((cell) =>
    isRecord(cell) && typeof cell.rc_image_digest === "string"
      ? cell.rc_image_digest
      : "missing",
  );
}

describe("T328 browser-matrix evidence gate", () => {
  it("records a closed production gate bound to the T297 digest and the required evidence refs", () => {
    const record = extractJsonFence(
      gate,
      "artifacts/rollout/browser-matrix-gate.md",
    );

    expect(record.schema_version).toBe("browser-matrix-gate/1");
    expect(record.task).toBe("T328");
    expect(record.handoff_status).toBe("pending");
    expect(record.production_gate).toBe("closed");
    expect(record.webkit_substitute).toBe(false);
    expect(record.playwright_webkit_role).toBe("supporting-automation-only");
    expect(record.axe_core_substitute).toBe(false);
    expect(record.procedures_are_passing_evidence).toBe(false);
    expect(record.handoffs_are_passing_evidence).toBe(false);
    expect(record.placeholders_are_passing_evidence).toBe(false);
    expect(record.rc_image_digest_ref).toBe(
      "artifacts/security/image-digest.txt",
    );
    expect(record.rc_image_digest).toBe(rcDigest);
    expect(record.acceptance_record_ref).toBe(
      "artifacts/acceptance/record.md",
    );

    expect(gate).toContain("FR-A11Y-011");
    expect(gate).toContain("CL-002");
    expect(gate).toContain("RISK-015");
    expect(gate).toContain("research.md");
    expect(gate).toContain("§14");
    expect(gate).toContain("Playwright WebKit");
    expect(gate).toContain("supporting");
    expect(gate).toContain("MUST NOT");
    expect(gate).toContain("_unexecuted_");
    expect(gate).toMatch(/\bpending\b/);
    expect(gate).toMatch(/\bclosed\b/);
  });

  it("verifies the available Chrome, Edge, and Firefox execution records against the RC digest", () => {
    const chromeEdgeMarkdown = readFileSync(
      join(repoRoot, "artifacts/browser/chrome-edge-execution.md"),
      "utf8",
    );
    const firefoxMarkdown = readFileSync(
      join(repoRoot, "artifacts/browser/firefox-execution.md"),
      "utf8",
    );
    const chromeEdge = extractJsonFence(
      chromeEdgeMarkdown,
      "artifacts/browser/chrome-edge-execution.md",
    );
    const firefox = extractJsonFence(
      firefoxMarkdown,
      "artifacts/browser/firefox-execution.md",
    );

    expect(chromeEdgeMarkdown).not.toMatch(/_unexecuted_/);
    expect(firefoxMarkdown).not.toMatch(/_unexecuted_/);
    expect(chromeEdge.schema_version).toBe("chrome-edge-execution/1");
    expect(firefox.schema_version).toBe("firefox-execution/1");
    expect(chromeEdge.rc_image_digest).toBe(rcDigest);
    expect(firefox.rc_image_digest).toBe(rcDigest);
    expect(cellDigests(chromeEdge)).toEqual([
      rcDigest,
      rcDigest,
      rcDigest,
      rcDigest,
    ]);
    expect(cellDigests(firefox)).toEqual([rcDigest, rcDigest]);
    expect(validateChromeEdgeExecutionRecord(chromeEdge, chromeEdgeProcedure)).toEqual({
      valid: true,
    });
    expect(validateFirefoxExecutionRecord(firefox, firefoxProcedure)).toEqual({
      valid: true,
    });
    expect(cellResults(chromeEdge)).toEqual(["fail", "fail", "fail", "fail"]);
    expect(cellResults(firefox)).toEqual(["fail", "fail"]);

    const gateRecord = extractJsonFence(
      gate,
      "artifacts/rollout/browser-matrix-gate.md",
    );
    expect(gateRecord.chrome_edge).toEqual({
      execution_record_ref: "artifacts/browser/chrome-edge-execution.md",
      procedure_ref: "artifacts/browser/chrome-edge-procedure.md",
      validator:
        "web/chrome-edge-execution-record.ts#validateChromeEdgeExecutionRecord",
      record_present: true,
      digest_match: true,
      validator_accepted: true,
      cell_results: "fail",
      passing_evidence: false,
    });
    expect(gateRecord.firefox).toEqual({
      execution_record_ref: "artifacts/browser/firefox-execution.md",
      procedure_ref: "artifacts/browser/firefox-procedure.md",
      validator: "web/firefox-execution-record.ts#validateFirefoxExecutionRecord",
      record_present: true,
      digest_match: true,
      validator_accepted: true,
      cell_results: "fail",
      passing_evidence: false,
    });
  });

  it("references Safari and assistive-technology handoffs without treating them as passing evidence", () => {
    const safariExecutionPath = join(
      repoRoot,
      "artifacts/browser/safari-execution.md",
    );
    const assistiveTechnologyExecutionPath = join(
      repoRoot,
      "artifacts/browser/assistive-technology-execution.md",
    );
    const safariHandoffRecord = extractJsonFence(
      safariHandoff,
      "artifacts/rollout/safari-manual-gate.md",
    );
    const assistiveTechnologyHandoffRecord = extractJsonFence(
      assistiveTechnologyHandoff,
      "artifacts/rollout/assistive-technology-manual-gate.md",
    );
    const gateRecord = extractJsonFence(
      gate,
      "artifacts/rollout/browser-matrix-gate.md",
    );

    expect(existsSync(safariExecutionPath)).toBe(false);
    expect(existsSync(assistiveTechnologyExecutionPath)).toBe(false);
    expect(safariHandoffRecord.production_gate).toBe("closed");
    expect(safariHandoffRecord.handoff_status).toBe("pending");
    expect(assistiveTechnologyHandoffRecord.production_gate).toBe("closed");
    expect(assistiveTechnologyHandoffRecord.handoff_status).toBe("pending");
    expect(gateRecord.safari).toEqual({
      handoff_ref: "artifacts/rollout/safari-manual-gate.md",
      procedure_ref: "artifacts/browser/safari-procedure.md",
      execution_record_ref: "artifacts/browser/safari-execution.md",
      validator: "web/safari-execution-record.ts#validateSafariExecutionRecord",
      record_present: false,
      handoff_status: "pending",
      passing_evidence: false,
    });
    expect(gateRecord.assistive_technology).toEqual({
      handoff_ref: "artifacts/rollout/assistive-technology-manual-gate.md",
      procedure_ref: "artifacts/browser/assistive-technology-procedure.md",
      execution_record_ref:
        "artifacts/browser/assistive-technology-execution.md",
      validator:
        "web/assistive-technology-execution-record.ts#validateAssistiveTechnologyExecutionRecord",
      record_present: false,
      handoff_status: "pending",
      passing_evidence: false,
    });
    expect(gate).toContain("artifacts/rollout/safari-manual-gate.md");
    expect(gate).toContain(
      "artifacts/rollout/assistive-technology-manual-gate.md",
    );
    expect(gate).not.toMatch(/"schema_version": "safari-execution\/1"/);
    expect(gate).not.toMatch(
      /"schema_version": "assistive-technology-execution\/1"/,
    );

    if (existsSync(safariExecutionPath)) {
      const execution = extractJsonFence(
        readFileSync(safariExecutionPath, "utf8"),
        "artifacts/browser/safari-execution.md",
      );
      expect(execution.rc_image_digest).toBe(rcDigest);
      expect(validateSafariExecutionRecord(execution, safariProcedure)).toEqual({
        valid: true,
      });
    }
    if (existsSync(assistiveTechnologyExecutionPath)) {
      const execution = extractJsonFence(
        readFileSync(assistiveTechnologyExecutionPath, "utf8"),
        "artifacts/browser/assistive-technology-execution.md",
      );
      expect(execution.rc_image_digest).toBe(rcDigest);
      expect(
        validateAssistiveTechnologyExecutionRecord(
          execution,
          assistiveTechnologyProcedure,
        ),
      ).toEqual({ valid: true });
    }
  });

  it("keeps Playwright WebKit supporting-only and does not accept procedures, handoffs, or placeholders as a pass", () => {
    const webkit = playwrightConfig.projects?.find(
      (project) => project.name === "webkit",
    );
    expect(webkit).toBeDefined();
    expect(webkit?.metadata).toEqual({
      evidenceRole: "supporting-automation-only",
    });
    expect((playwrightConfig.projects ?? []).map((project) => project.name)).toEqual(
      ["chromium", "firefox", "webkit"],
    );

    const gateRecord = extractJsonFence(
      gate,
      "artifacts/rollout/browser-matrix-gate.md",
    );
    expect(gateRecord.production_gate).toBe("closed");
    expect(gateRecord.procedures_are_passing_evidence).toBe(false);
    expect(gateRecord.handoffs_are_passing_evidence).toBe(false);
    expect(gateRecord.placeholders_are_passing_evidence).toBe(false);
    expect(gateRecord.webkit_substitute).toBe(false);
    expect(gate).toContain("devices[\"Desktop Safari\"]");
    expect(gate).toContain("placeholder");
    expect(gate).toContain("guided_server");
  });
});
