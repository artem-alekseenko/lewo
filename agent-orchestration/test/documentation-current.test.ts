import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

import { SUPPORTED_ORCHESTRATION_POLICY_VERSION } from "../src/contracts/enums.js";

const packageRoot = path.resolve(__dirname, "../..");
const operatorDocuments = [
  path.join(packageRoot, "README.md"),
  path.join(packageRoot, "../specs/002-agent-orchestration/quickstart.md"),
];

describe("operator documentation stays aligned with new-start policy", () => {
  for (const documentPath of operatorDocuments) {
    it(`${path.basename(documentPath)} uses the supported orchestration policy in CLI examples`, () => {
      const markdown = fs.readFileSync(documentPath, "utf8");
      const examples = [...markdown.matchAll(/--orchestration-policy-version\s+(\d+\.\d+\.\d+)/g)];
      assert.ok(examples.length > 0, "operator guide must contain a concrete CLI example");
      for (const example of examples) {
        assert.equal(example[1], SUPPORTED_ORCHESTRATION_POLICY_VERSION);
      }
    });
  }
});
