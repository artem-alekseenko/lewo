import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  MODEL_ACTIVITY_SETTLEMENT_RESERVE_MS,
  MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT,
  MODEL_PROCESS_MAX_TIMEOUT_MS,
} from "../src/pure/model-activity-timeouts.js";

describe("TA031 model Activity timeout envelope", () => {
  it("leaves a settlement reserve after the longest permitted model process", () => {
    assert.equal(MODEL_ACTIVITY_START_TO_CLOSE_TIMEOUT, "35m");
    assert.equal(MODEL_PROCESS_MAX_TIMEOUT_MS, 30 * 60 * 1000);
    assert.equal(MODEL_ACTIVITY_SETTLEMENT_RESERVE_MS, 5 * 60 * 1000);
    assert.ok(MODEL_ACTIVITY_SETTLEMENT_RESERVE_MS > 0);
    assert.equal(
      MODEL_PROCESS_MAX_TIMEOUT_MS + MODEL_ACTIVITY_SETTLEMENT_RESERVE_MS,
      35 * 60 * 1000,
    );
  });
});
