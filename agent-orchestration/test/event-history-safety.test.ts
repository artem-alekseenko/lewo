import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  assertEventHistorySafe,
  decodeStrictBase64,
  extractWorkflowExecutionStartedInput,
  validateEventHistoryJson,
  validateEventHistorySafety,
} from "../src/replay/event-history-safety.js";

/** Clearly synthetic sentinel — not a real secret. */
const SYNTHETIC_SECRET = "SYNTHETIC_LEWO_SECRET_SENTINEL_DO_NOT_USE";
const SYNTHETIC_PATH = "/home/synthetic-user/lewo-forbidden-path/";

function encodeJsonPlainPayload(value: unknown): {
  metadata: { encoding: string };
  data: string;
} {
  return {
    metadata: {
      encoding: Buffer.from("json/plain", "utf8").toString("base64"),
    },
    data: Buffer.from(JSON.stringify(value), "utf8").toString("base64"),
  };
}

function historyWithPayload(payload: unknown): unknown {
  return {
    events: [
      {
        eventType: "EVENT_TYPE_WORKFLOW_EXECUTION_STARTED",
        workflowExecutionStartedEventAttributes: {
          workflowId: "lewo:v1:repo:task",
          input: {
            payloads: [payload],
          },
        },
      },
    ],
  };
}

describe("Event History safety validator (FR-ORCH-019 / FR-ORCH-035)", () => {
  it("accepts a minimal clean history with json/plain payloads", () => {
    const history = historyWithPayload(
      encodeJsonPlainPayload({
        repositoryKey: "repo",
        policyVersion: "1.0.0",
        orchestrationPolicyVersion: "1.0.0",
      }),
    );
    const result = validateEventHistorySafety(history);
    assert.equal(result.ok, true, formatViolations(result.violations));
    assertEventHistorySafe(JSON.stringify(history));
  });

  it("rejects forbidden content present only inside Base64 payload data", () => {
    const history = historyWithPayload(
      encodeJsonPlainPayload({
        note: "benign",
        pathLeak: SYNTHETIC_PATH,
        secret: SYNTHETIC_SECRET,
      }),
    );

    const raw = JSON.stringify(history);
    assert.equal(
      raw.includes(SYNTHETIC_PATH),
      false,
      "regression setup: forbidden path must not appear in raw JSON text",
    );
    assert.equal(
      raw.includes(SYNTHETIC_SECRET),
      false,
      "regression setup: synthetic secret must not appear in raw JSON text",
    );

    const result = validateEventHistoryJson(raw);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some(
        (v) => v.reason.includes("path") || v.excerpt.includes("synthetic-user"),
      ),
      `expected path violation, got: ${formatViolations(result.violations)}`,
    );
    assert.ok(
      result.violations.some(
        (v) =>
          v.reason.includes("secret") || v.excerpt.includes(SYNTHETIC_SECRET),
      ),
      `expected secret violation, got: ${formatViolations(result.violations)}`,
    );
  });

  it("rejects Task Token / prompt markers hidden in Base64 payload data", () => {
    const history = {
      events: [
        {
          eventType: "EVENT_TYPE_ACTIVITY_TASK_SCHEDULED",
          activityTaskScheduledEventAttributes: {
            input: {
              payloads: [
                encodeJsonPlainPayload({
                  taskToken: "SYNTHETIC_LEWO_TASK_TOKEN_SENTINEL",
                  prompt: "SYNTHETIC_LEWO_PROMPT_SENTINEL",
                }),
              ],
            },
          },
        },
      ],
    };
    const raw = JSON.stringify(history);
    assert.equal(raw.includes("SYNTHETIC_LEWO_TASK_TOKEN_SENTINEL"), false);
    assert.equal(raw.includes("SYNTHETIC_LEWO_PROMPT_SENTINEL"), false);

    const result = validateEventHistoryJson(raw);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some((v) => v.reason.includes("task-token")),
      formatViolations(result.violations),
    );
    assert.ok(
      result.violations.some((v) => v.reason.includes("prompt")),
      formatViolations(result.violations),
    );
  });

  it("rejects malformed Base64 payload data (Node-permissive garbage)", () => {
    // Node's Buffer.from(..., "base64") accepts this without throwing.
    const malformedData = "@@@not-canonical-base64@@@";
    assert.doesNotThrow(() => Buffer.from(malformedData, "base64"));
    assert.equal(decodeStrictBase64(malformedData), undefined);

    const history = historyWithPayload({
      metadata: {
        encoding: Buffer.from("json/plain", "utf8").toString("base64"),
      },
      data: malformedData,
    });
    const result = validateEventHistorySafety(history);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some((v) => v.reason === "payload-data-malformed-base64"),
      formatViolations(result.violations),
    );
  });

  it("rejects malformed Base64 metadata.encoding", () => {
    const malformedEncoding = "!!bad-encoding-base64!!";
    assert.equal(decodeStrictBase64(malformedEncoding), undefined);

    const history = historyWithPayload({
      metadata: { encoding: malformedEncoding },
      data: Buffer.from("{}", "utf8").toString("base64"),
    });
    const result = validateEventHistorySafety(history);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some(
        (v) => v.reason === "payload-encoding-malformed-base64",
      ),
      formatViolations(result.violations),
    );
  });

  it("rejects missing metadata.encoding", () => {
    const history = historyWithPayload({
      metadata: {},
      data: Buffer.from('{"ok":true}', "utf8").toString("base64"),
    });
    const result = validateEventHistorySafety(history);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some((v) => v.reason === "payload-encoding-missing"),
      formatViolations(result.violations),
    );
  });

  it("rejects unsupported/non-inspectable payload encoding", () => {
    const history = historyWithPayload({
      metadata: {
        encoding: Buffer.from("binary/encrypted", "utf8").toString("base64"),
      },
      data: Buffer.from("SYNTHETIC_OPAQUE_BYTES", "utf8").toString("base64"),
    });
    const result = validateEventHistorySafety(history);
    assert.equal(result.ok, false);
    assert.ok(
      result.violations.some(
        (v) =>
          v.reason === "payload-encoding-unsupported" &&
          v.excerpt.includes("binary/encrypted"),
      ),
      formatViolations(result.violations),
    );
  });

  it("policy-version extraction throws when encoding is missing or invalid", () => {
    const missingEncoding = historyWithPayload({
      metadata: {},
      data: Buffer.from(
        JSON.stringify({
          policyVersion: "1.0.0",
          orchestrationPolicyVersion: "1.0.0",
        }),
        "utf8",
      ).toString("base64"),
    });
    assert.throws(
      () => extractWorkflowExecutionStartedInput(missingEncoding),
      /encoding invalid|encoding missing|payload-encoding-missing/,
    );

    const malformedEncoding = historyWithPayload({
      metadata: { encoding: "###" },
      data: Buffer.from(
        JSON.stringify({
          policyVersion: "1.0.0",
          orchestrationPolicyVersion: "1.0.0",
        }),
        "utf8",
      ).toString("base64"),
    });
    assert.throws(
      () => extractWorkflowExecutionStartedInput(malformedEncoding),
      /encoding invalid|malformed-base64/,
    );

    const unsupportedEncoding = historyWithPayload({
      metadata: {
        encoding: Buffer.from("binary/encrypted", "utf8").toString("base64"),
      },
      data: Buffer.from(
        JSON.stringify({
          policyVersion: "1.0.0",
          orchestrationPolicyVersion: "1.0.0",
        }),
        "utf8",
      ).toString("base64"),
    });
    assert.throws(
      () => extractWorkflowExecutionStartedInput(unsupportedEncoding),
      /encoding invalid|unsupported/,
    );
  });
});

function formatViolations(
  violations: readonly { path: string; reason: string; excerpt: string }[],
): string {
  return violations.map((v) => `${v.path}:${v.reason}`).join(", ");
}
