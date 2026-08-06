import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { randomUUID } from "node:crypto";
import type { ArtifactBinding } from "../../src/contracts/artifacts.js";
import type { ExecutionScopeKey } from "../../src/contracts/identifiers.js";
import { brandArtifactDigest } from "../../src/decode/digests.js";
import { decodeArtifactRef } from "../../src/decode/artifacts.js";
import { deriveExecutionScopeKey } from "../../src/pure/execution-scope.js";
import { ConfigRepositoryRegistry } from "../../src/workspace/repository-registry.js";
import { WorkspaceService } from "../../src/workspace/service.js";
import {
  makeDevCapabilityLayout,
  workspaceCapabilitiesFromLayout,
  type DevCapabilityLayout,
} from "./ta013-capabilities.js";

export const TA007_NAMESPACE = "lewo-agent-dev";
export const TA007_REPO_KEY = "demo-repo";
export const TA007_TASK_KEY = "demo-task";

export function makeGitRepo(): { repoRoot: string; headCommit: string } {
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-git-repo-"));
  run(repoRoot, ["git", "init"]);
  run(repoRoot, ["git", "config", "user.email", "ta007@example.test"]);
  run(repoRoot, ["git", "config", "user.name", "TA007"]);
  // Avoid odd default-branch surprises across git versions.
  run(repoRoot, ["git", "checkout", "-b", "main"]);
  fs.writeFileSync(path.join(repoRoot, "README.md"), "base\n", "utf8");
  run(repoRoot, ["git", "add", "README.md"]);
  run(repoRoot, ["git", "commit", "-m", "initial"]);
  const headCommit = run(repoRoot, ["git", "rev-parse", "HEAD"]).trim();
  return { repoRoot, headCommit };
}

export function makeWorkspaceService(repoRoot: string): {
  /** Development LEWO_STORAGE_ROOT parent (capability layout base). */
  storageRoot: string;
  layout: DevCapabilityLayout;
  service: WorkspaceService;
  registry: ConfigRepositoryRegistry;
} {
  const layout = makeDevCapabilityLayout("lewo-ta007-store-");
  const capabilities = workspaceCapabilitiesFromLayout(layout, {
    repositoryKey: TA007_REPO_KEY,
    repositoryRoot: repoRoot,
  });
  const registry = new ConfigRepositoryRegistry(capabilities.repository);
  const service = new WorkspaceService({
    capabilities,
    repositoryRegistry: registry,
  });
  return { storageRoot: layout.baseRoot, layout, service, registry };
}

export function scopeFor(input: {
  workflowId: string;
  requestCorrelationId: string;
  namespace?: string;
}): ExecutionScopeKey {
  return deriveExecutionScopeKey({
    namespace: input.namespace ?? TA007_NAMESPACE,
    workflowId: input.workflowId,
    requestCorrelationId: input.requestCorrelationId,
  });
}

export function newCorrelationId(): string {
  return randomUUID();
}

export function writeWorktreeFile(
  worktreeAbs: string,
  relativePath: string,
  contents: string,
): void {
  const abs = path.join(worktreeAbs, relativePath);
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  fs.writeFileSync(abs, contents, "utf8");
}

export function deleteWorktreeFile(
  worktreeAbs: string,
  relativePath: string,
): void {
  fs.unlinkSync(path.join(worktreeAbs, relativePath));
}

export function fakeImplementationReportBinding(
  suffix = "impl",
): ArtifactBinding {
  const hex = "ab".repeat(32);
  return {
    ref: decodeArtifactRef(`ar1.${suffix.padEnd(64, "0").slice(0, 64)}`),
    digest: brandArtifactDigest(`sha256:${hex}`),
  };
}

function run(cwd: string, args: string[]): string {
  const result = spawnSync(args[0]!, args.slice(1), {
    cwd,
    encoding: "utf8",
  });
  if (result.status !== 0) {
    throw new Error(
      `command failed (${args.join(" ")}): ${result.stderr ?? result.stdout}`,
    );
  }
  return result.stdout ?? "";
}
