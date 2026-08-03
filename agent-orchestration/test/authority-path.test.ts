import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, it } from "node:test";
import {
  AuthorityPathError,
  resolveAuthorityFile,
  setRepositoryRootForTests,
} from "../src/validate/paths.js";
import {
  loadKnownRuleIds,
  resetKnownRuleIdsCacheForTests,
} from "../src/validate/known-rule-ids.js";
import { resetReportSchemaValidatorsForTests } from "../src/validate/report-schema.js";

afterEach(() => {
  setRepositoryRootForTests(undefined);
  resetKnownRuleIdsCacheForTests();
  resetReportSchemaValidatorsForTests();
});

describe("authority-path confinement (TA006)", () => {
  it("rejects policy/schema symlink that escapes .agent authority root", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-authority-"));
    try {
      const outside = path.join(tmp, "outside");
      const repo = path.join(tmp, "repo");
      const agent = path.join(repo, ".agent");
      const schemas = path.join(agent, "schemas");
      const policies = path.join(agent, "policies");
      fs.mkdirSync(schemas, { recursive: true });
      fs.mkdirSync(policies, { recursive: true });
      fs.mkdirSync(outside, { recursive: true });

      const secretPath = path.join(outside, "secret-schema.json");
      fs.writeFileSync(
        secretPath,
        JSON.stringify({ title: "escaped", type: "object" }),
      );
      fs.symlinkSync(
        secretPath,
        path.join(schemas, "implementation-report.schema.json"),
      );

      fs.writeFileSync(
        path.join(agent, "policy-set.json"),
        JSON.stringify({
          policy_version: "1.0.0",
          policies: [{ path: ".agent/policies/core.md", rule_id_prefix: "RV-CORE" }],
        }),
      );
      // Policy markdown also escapes via symlink.
      const outsidePolicy = path.join(outside, "escaped-policy.md");
      fs.writeFileSync(outsidePolicy, "### RV-CORE-001 — Escaped\n");
      fs.symlinkSync(outsidePolicy, path.join(policies, "core.md"));

      setRepositoryRootForTests(repo);
      resetKnownRuleIdsCacheForTests();

      assert.throws(
        () =>
          resolveAuthorityFile(
            ".agent/schemas/implementation-report.schema.json",
          ),
        (err: unknown) =>
          err instanceof AuthorityPathError &&
          /authority/i.test(err.message) &&
          !err.message.includes("secret-schema") &&
          !err.message.includes(outside),
      );

      assert.throws(
        () => loadKnownRuleIds(),
        (err: unknown) =>
          err instanceof AuthorityPathError &&
          !err.message.includes("escaped-policy") &&
          !err.message.includes(outside),
      );
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("accepts real authority files under the repository .agent root", () => {
    const schemaPath = resolveAuthorityFile(
      ".agent/schemas/implementation-report.schema.json",
    );
    assert.ok(fs.existsSync(schemaPath));
    assert.ok(fs.statSync(schemaPath).isFile());
    const ids = loadKnownRuleIds();
    assert.ok(ids.size > 0);
  });
});
