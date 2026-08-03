import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { agentOrchestrationRoot } from "./helpers/package-paths.js";
import {
  artifactMapEntries,
  makePassedValidationInput,
  makeReviewInput,
} from "./helpers/ta006-fixtures.js";

function cliPath(): string {
  const candidates = [
    path.join(
      agentOrchestrationRoot(),
      "dist-test",
      "src",
      "cli",
      "report-validate.js",
    ),
    path.join(agentOrchestrationRoot(), "dist", "cli", "report-validate.js"),
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error(
    `report-validate CLI not built; looked for ${candidates.join(" | ")}`,
  );
}

function runCli(
  args: string[],
): { status: number | null; stdout: string; stderr: string } {
  const result = spawnSync(
    process.execPath,
    [cliPath(), ...args],
    {
      encoding: "utf8",
      env: process.env,
    },
  );
  return {
    status: result.status,
    stdout: result.stdout,
    stderr: result.stderr,
  };
}

function writeJson(dir: string, name: string, value: unknown): string {
  const filePath = path.join(dir, name);
  fs.writeFileSync(filePath, JSON.stringify(value, null, 2));
  return filePath;
}

function writeStoreArtifacts(
  artifactsDir: string,
  store: Map<string, Uint8Array>,
  mutateReportRef?: string,
): Array<{ ref: string; path: string }> {
  fs.mkdirSync(artifactsDir, { recursive: true });
  const mappings: Array<{ ref: string; path: string }> = [];
  for (const [ref, bytes] of store) {
    const rel = `${ref}.bin`;
    const payload =
      mutateReportRef !== undefined && ref === mutateReportRef
        ? Buffer.concat([Buffer.from(bytes), Buffer.from("x")])
        : Buffer.from(bytes);
    fs.writeFileSync(path.join(artifactsDir, rel), payload);
    mappings.push({ ref, path: rel });
  }
  return mappings;
}

describe("report:validate CLI (TA006)", () => {
  it("60. successful implementation validation exits 0", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const mappings = writeStoreArtifacts(artifactsDir, store);
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 0, result.stderr);
      const body = JSON.parse(result.stdout) as { ok: boolean };
      assert.equal(body.ok, true);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("61. successful review validation exits 0", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makeReviewInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const mappings = writeStoreArtifacts(artifactsDir, store);
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "review",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 0, result.stderr);
      const body = JSON.parse(result.stdout) as { ok: boolean };
      assert.equal(body.ok, true);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("62. digest mismatch exits non-zero with typed code", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const mappings = writeStoreArtifacts(
        artifactsDir,
        store,
        input.candidate.report.ref,
      );
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.notEqual(result.status, 0);
      const body = JSON.parse(result.stderr) as {
        ok: boolean;
        kind: string;
        code: string;
      };
      assert.equal(body.ok, false);
      assert.equal(body.kind, "validation_rejection");
      assert.equal(body.code, "artifact_digest_mismatch");
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("63. malformed input exits non-zero", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const inputPath = path.join(tmp, "bad.json");
      fs.writeFileSync(inputPath, "{");
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: tmp,
        mappings: [],
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.notEqual(result.status, 0);
      const body = JSON.parse(result.stderr) as { ok: boolean; kind: string };
      assert.equal(body.ok, false);
      assert.equal(body.kind, "cli_error");
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("64. artifact mapping cannot escape configured local root", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      fs.mkdirSync(artifactsDir);
      for (const [ref, bytes] of store) {
        fs.writeFileSync(path.join(artifactsDir, `${ref}.bin`), bytes);
      }
      const mappings = [
        { ref: input.candidate.report.ref, path: "../secret.bin" },
        ...(input.candidate.source.kind === "validation"
          ? [
              {
                ref: input.candidate.source.validationResult.ref,
                path: `${input.candidate.source.validationResult.ref}.bin`,
              },
            ]
          : []),
      ];
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      fs.writeFileSync(path.join(tmp, "secret.bin"), "secret-value");
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /escape|rejected/i);
      assert.doesNotMatch(result.stderr, /secret-value/);
      assert.doesNotMatch(result.stdout, /secret-value/);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("65. symlink escape rejected", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const outside = path.join(tmp, "outside");
      fs.mkdirSync(artifactsDir);
      fs.mkdirSync(outside);
      const secretPath = path.join(outside, "secret.bin");
      fs.writeFileSync(secretPath, "symlink-secret");
      for (const [ref, bytes] of store) {
        if (ref === input.candidate.report.ref) {
          fs.symlinkSync(secretPath, path.join(artifactsDir, `${ref}.bin`));
        } else {
          fs.writeFileSync(path.join(artifactsDir, `${ref}.bin`), bytes);
        }
      }
      const mappings = artifactMapEntries(store);
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /escape|rejected/i);
      assert.doesNotMatch(result.stderr, /symlink-secret/);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("66. missing ArtifactRef mapping rejected", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      fs.mkdirSync(artifactsDir);
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings: [],
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /missing ArtifactRef mapping/i);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("67. output does not contain artifact contents/secrets", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const secret = "SUPER_SECRET_ARTIFACT_BODY_9f3a";
      const { input, store } = makePassedValidationInput({
        validationText: JSON.stringify({ secret }),
      });
      const artifactsDir = path.join(tmp, "artifacts");
      const mappings = writeStoreArtifacts(
        artifactsDir,
        store,
        input.candidate.report.ref,
      );
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.notEqual(result.status, 0);
      assert.doesNotMatch(result.stdout, new RegExp(secret));
      assert.doesNotMatch(result.stderr, new RegExp(secret));
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("68. exact duplicate ref/path mapping entry rejected", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const base = writeStoreArtifacts(artifactsDir, store);
      const mappings = [
        ...base,
        { ref: input.candidate.report.ref, path: `${input.candidate.report.ref}.bin` },
      ];
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /duplicate ArtifactRef mapping/i);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("69. conflicting ArtifactRef mapping (same ref, different paths) rejected", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      const base = writeStoreArtifacts(artifactsDir, store);
      const mappings = [
        ...base,
        { ref: input.candidate.report.ref, path: "other-path.bin" },
      ];
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /conflicting ArtifactRef mapping/i);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("70a. candidate policyVersion mismatch exits 1 with agent_policy_version_mismatch", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const raw = JSON.parse(JSON.stringify(input)) as {
        candidate: { policyVersion: string };
      };
      raw.candidate.policyVersion = "9.9.9";
      const artifactsDir = path.join(tmp, "artifacts");
      const mappings = writeStoreArtifacts(artifactsDir, store);
      const inputPath = writeJson(tmp, "input.json", raw);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 1, result.stderr);
      const body = JSON.parse(result.stderr) as {
        ok: boolean;
        kind: string;
        code: string;
      };
      assert.equal(body.ok, false);
      assert.equal(body.kind, "validation_rejection");
      assert.equal(body.code, "agent_policy_version_mismatch");
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("70. absolute mapped path rejected", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ta006-cli-"));
    try {
      const { input, store } = makePassedValidationInput();
      const artifactsDir = path.join(tmp, "artifacts");
      writeStoreArtifacts(artifactsDir, store);
      const mappings = [
        {
          ref: input.candidate.report.ref,
          path: path.join(artifactsDir, `${input.candidate.report.ref}.bin`),
        },
        ...(input.candidate.source.kind === "validation"
          ? [
              {
                ref: input.candidate.source.validationResult.ref,
                path: `${input.candidate.source.validationResult.ref}.bin`,
              },
            ]
          : []),
      ];
      const inputPath = writeJson(tmp, "input.json", input);
      const mapPath = writeJson(tmp, "map.json", {
        rootDirectory: artifactsDir,
        mappings,
      });
      const result = runCli([
        "implementation",
        "--input",
        inputPath,
        "--artifact-map",
        mapPath,
      ]);
      assert.equal(result.status, 2);
      assert.match(result.stderr, /absolute|rejected/i);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });
});
