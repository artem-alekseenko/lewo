import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { describe, it } from "node:test";
import { ReportValidationRejection } from "../src/validate/errors.js";
import {
  validateImplementationReportBytes,
  validateReviewResultBytes,
} from "../src/validate/report-schema.js";
import { repositoryRoot } from "../src/validate/paths.js";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  REPORT_TASK_ID,
  completedImplementationReport,
  changesRequiredReviewResult,
  acceptedReviewResult,
} from "./helpers/ta006-fixtures.js";

const HELPER = path.join(
  agentOrchestrationRoot(),
  "test",
  "helpers",
  "python-report-parity.py",
);

function pythonDiagnostics(
  kind: "implementation" | "review",
  report: unknown,
): string[] {
  const result = spawnSync(
    "python3",
    [HELPER, "--kind", kind, "--repo-root", repositoryRoot()],
    {
      encoding: "utf8",
      input: JSON.stringify(report),
      cwd: repositoryRoot(),
    },
  );
  assert.ok(
    result.status === 0 || result.status === 1,
    `python parity helper failed: status=${result.status} stderr=${result.stderr}`,
  );
  const body = JSON.parse(result.stdout) as {
    ok: boolean;
    diagnostics: string[];
  };
  assert.ok(Array.isArray(body.diagnostics));
  return body.diagnostics;
}

function assertPythonAndTsRejectImplementation(report: unknown): void {
  const diagnostics = pythonDiagnostics("implementation", report);
  assert.ok(
    diagnostics.length > 0,
    "Python diagnostics must be non-empty for the mutated report",
  );
  const bytes = new TextEncoder().encode(JSON.stringify(report));
  assert.throws(
    () => validateImplementationReportBytes(bytes),
    (err: unknown) =>
      err instanceof ReportValidationRejection &&
      err.code === "implementation_report_invalid",
  );
}

function assertPythonAndTsRejectReview(report: unknown): void {
  const diagnostics = pythonDiagnostics("review", report);
  assert.ok(
    diagnostics.length > 0,
    "Python diagnostics must be non-empty for the mutated report",
  );
  const bytes = new TextEncoder().encode(JSON.stringify(report));
  assert.throws(
    () => validateReviewResultBytes(bytes),
    (err: unknown) =>
      err instanceof ReportValidationRejection &&
      err.code === "review_result_invalid",
  );
}

describe("runtime ↔ verify-agent-policies.py parity (TA006)", () => {
  it("whitespace-only output_ref rejected (Python meaningful non-empty)", () => {
    const report = JSON.parse(completedImplementationReport()) as {
      commands: Array<Record<string, unknown>>;
    };
    report.commands[0]!.output_ref = "   ";
    assertPythonAndTsRejectImplementation(report);
  });

  it("whitespace-only notes on not_run rejected", () => {
    const report = JSON.parse(completedImplementationReport()) as {
      status: string;
      commands: Array<Record<string, unknown>>;
      blockers: unknown[];
      git: Record<string, unknown>;
      requirement_mapping: unknown[];
    };
    report.status = "blocked";
    report.blockers = [{ description: "env", category: "environment" }];
    report.git = { commit_created: false, commit_sha: null };
    report.commands = [
      {
        command: "docker info",
        status: "not_run",
        required: true,
        exit_code: null,
        output_ref: null,
        notes: "   ",
      },
    ];
    assertPythonAndTsRejectImplementation(report);
  });

  it("whitespace-only commit_sha with commit_created true rejected", () => {
    const report = JSON.parse(completedImplementationReport()) as {
      git: Record<string, unknown>;
    };
    report.git = { commit_created: true, commit_sha: "   " };
    assertPythonAndTsRejectImplementation(report);
  });

  it("completed + partial mapping without required:false rejected (absent => required)", () => {
    const report = JSON.parse(completedImplementationReport()) as {
      requirement_mapping: Array<Record<string, unknown>>;
    };
    report.requirement_mapping = [
      {
        requirement_ref: "AC-ORCH-159",
        satisfaction: "partial",
        evidence: "partial only",
        // required deliberately omitted → Python mapping_is_required => true
      },
    ];
    const diagnostics = pythonDiagnostics("implementation", report);
    assert.ok(diagnostics.length > 0);
    assert.ok(diagnostics.some((m) => /partial/i.test(m)));
    const bytes = new TextEncoder().encode(JSON.stringify(report));
    assert.throws(
      () => validateImplementationReportBytes(bytes),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid" &&
        /partial/i.test(err.message),
    );
  });

  it("completed + incomplete mappings with required:false accepted", () => {
    for (const satisfaction of [
      "partial",
      "blocked",
      "unsatisfied",
    ] as const) {
      const report = JSON.parse(completedImplementationReport()) as {
        requirement_mapping: Array<Record<string, unknown>>;
      };
      report.requirement_mapping = [
        {
          requirement_ref: "CONTEXT-ONLY",
          satisfaction,
          evidence: "Deferred or external work is outside this task.",
          required: false,
        },
      ];
      assert.deepEqual(pythonDiagnostics("implementation", report), []);
      const bytes = new TextEncoder().encode(JSON.stringify(report));
      assert.doesNotThrow(() => validateImplementationReportBytes(bytes));
    }
  });

  it("unknown finding rule_id rejected", () => {
    const review = JSON.parse(changesRequiredReviewResult()) as {
      findings: Array<Record<string, unknown>>;
    };
    review.findings[0]!.rule_id = "RV-FAKE-999";
    const diagnostics = pythonDiagnostics("review", review);
    assert.ok(diagnostics.some((m) => /known rule ID/i.test(m)));
    const bytes = new TextEncoder().encode(JSON.stringify(review));
    assert.throws(
      () => validateReviewResultBytes(bytes),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid" &&
        /known rule ID/i.test(err.message),
    );
  });

  it("unknown blocker rule_id rejected", () => {
    const report = {
      schema_version: "1.0.0",
      task_id: REPORT_TASK_ID,
      status: "blocked",
      summary: "blocked with unknown rule",
      initial_git_state: { clean: true, status_short: "" },
      changed_files: [],
      requirement_mapping: [
        {
          requirement_ref: "gate",
          satisfaction: "blocked",
          evidence: "blocked",
          required: true,
        },
      ],
      commands: [
        {
          command: "true",
          status: "not_run",
          required: true,
          exit_code: null,
          output_ref: null,
          notes: "blocked",
        },
      ],
      generated_artifacts: [],
      deviations: [],
      blockers: [
        {
          description: "unknown rule",
          category: "environment",
          rule_id: "RV-FAKE-001",
        },
      ],
      git: { commit_created: false, commit_sha: null },
    };
    const diagnostics = pythonDiagnostics("implementation", report);
    assert.ok(diagnostics.some((m) => /known rule ID/i.test(m)));
    const bytes = new TextEncoder().encode(JSON.stringify(report));
    assert.throws(
      () => validateImplementationReportBytes(bytes),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid" &&
        /known rule ID/i.test(err.message),
    );
  });

  it("unknown implementation deviations[].rule_id rejected", () => {
    const report = JSON.parse(completedImplementationReport()) as {
      deviations: Array<Record<string, unknown>>;
    };
    report.deviations = [
      {
        description: "temporary deviation",
        justification: "test fixture",
        rule_id: "RV-FAKE-010",
      },
    ];
    const diagnostics = pythonDiagnostics("implementation", report);
    assert.ok(diagnostics.some((m) => /deviations\[0\]\.rule_id/i.test(m)));
    const bytes = new TextEncoder().encode(JSON.stringify(report));
    assert.throws(
      () => validateImplementationReportBytes(bytes),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "implementation_report_invalid" &&
        /deviations\[0\]\.rule_id/i.test(err.message),
    );
  });

  it("unknown review residual_risks[].rule_id rejected", () => {
    const review = JSON.parse(acceptedReviewResult()) as {
      residual_risks: Array<Record<string, unknown>>;
    };
    review.residual_risks = [
      {
        description: "residual",
        severity: "low",
        rule_id: "RV-FAKE-020",
      },
    ];
    const diagnostics = pythonDiagnostics("review", review);
    assert.ok(diagnostics.some((m) => /residual_risks\[0\]\.rule_id/i.test(m)));
    const bytes = new TextEncoder().encode(JSON.stringify(review));
    assert.throws(
      () => validateReviewResultBytes(bytes),
      (err: unknown) =>
        err instanceof ReportValidationRejection &&
        err.code === "review_result_invalid" &&
        /residual_risks\[0\]\.rule_id/i.test(err.message),
    );
  });
});
