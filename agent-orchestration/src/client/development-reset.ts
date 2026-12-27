/**
 * Reset of the local campaign data (LEWO-031 FR-012).
 *
 * The plan names everything that is deleted and everything that is kept. It
 * has a digest; applying needs that digest, so only a list that was printed
 * and approved can be deleted. A reset is refused while a campaign is not
 * finished, while the runtime runs and while a campaign worktree holds
 * unsaved changes.
 */

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DEV_CAPABILITY_SEGMENTS } from "../runtime/capability-ids.js";
import { sha256HexDigest } from "../validate/hash.js";

/** Logins of the reviewer backends live here, so it survives a reset. */
const KEPT_CAPABILITY = "reviewer-provider-state";

const DELETED_TOP_LEVEL = ["runs", "runtime"] as const;

const KEPT_TOP_LEVEL: Readonly<Record<string, string>> = {
  followups: "review findings to follow up",
  incidents: "orchestration incidents",
  "model-runtime-profile": "model profile",
};

export interface CampaignWorktree {
  readonly path: string;
  readonly changedFiles: number;
}

export interface DevelopmentResetPlan {
  readonly storageRoot: string;
  /** Paths relative to the storage root, sorted. */
  readonly delete: readonly string[];
  /** Git worktrees of campaigns; they lie inside a deleted path. */
  readonly worktrees: readonly CampaignWorktree[];
  /** The local Temporal database with the recorded campaigns. */
  readonly temporalHistory: "deleted";
  readonly keep: readonly { readonly path: string; readonly reason: string }[];
  readonly digest: string;
}

export interface DevelopmentResetState {
  readonly openWorkflowIds: readonly string[];
  readonly runtimeState: "absent" | "valid" | "unreadable";
}

function git(repositoryRoot: string, args: readonly string[]): string {
  const result = spawnSync("git", ["-C", repositoryRoot, ...args], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.status !== 0) {
    throw new Error(`git ${args[0] ?? ""} failed: ${result.stderr.trim()}`);
  }
  return result.stdout;
}

function isInside(root: string, candidate: string): boolean {
  const relative = path.relative(root, candidate);
  return (
    relative.length > 0 && !relative.startsWith("..") && !path.isAbsolute(relative)
  );
}

export function listCampaignWorktrees(
  repositoryRoot: string,
  storageRoot: string,
): CampaignWorktree[] {
  const workspaces = path.join(storageRoot, ...DEV_CAPABILITY_SEGMENTS.workspaces);
  return git(repositoryRoot, ["worktree", "list", "--porcelain"])
    .split("\n")
    .filter((line) => line.startsWith("worktree "))
    .map((line) => line.slice("worktree ".length))
    .filter((worktree) => isInside(workspaces, worktree))
    .sort()
    .map((worktree) => ({
      path: worktree,
      changedFiles: fs.existsSync(worktree)
        ? git(worktree, ["status", "--porcelain"]).split("\n").filter(Boolean).length
        : 0,
    }));
}

export function planDevelopmentReset(input: {
  readonly storageRoot: string;
  readonly repositoryRoot: string;
}): DevelopmentResetPlan {
  const storageRoot = fs.realpathSync(input.storageRoot);
  const deleted: string[] = [];
  const keep: { path: string; reason: string }[] = [];
  const capabilityDirs = new Set(
    Object.values(DEV_CAPABILITY_SEGMENTS).map((segments) =>
      segments.slice(0, 2).join("/"),
    ),
  );

  for (const name of fs.readdirSync(storageRoot).sort()) {
    if ((DELETED_TOP_LEVEL as readonly string[]).includes(name)) {
      deleted.push(name);
    } else if (name === "cap") {
      for (const child of fs.readdirSync(path.join(storageRoot, name)).sort()) {
        const relative = `${name}/${child}`;
        if (child === KEPT_CAPABILITY) {
          keep.push({ path: relative, reason: "logins of the reviewer backends" });
        } else if (capabilityDirs.has(relative)) {
          deleted.push(relative);
        } else {
          keep.push({ path: relative, reason: "not created by the orchestrator" });
        }
      }
    } else {
      keep.push({
        path: name,
        reason: KEPT_TOP_LEVEL[name] ?? "not created by the orchestrator",
      });
    }
  }

  const worktrees = listCampaignWorktrees(input.repositoryRoot, storageRoot);
  const digest = sha256HexDigest(
    new TextEncoder().encode(
      JSON.stringify({ storageRoot, deleted, worktrees, keep }),
    ),
  );
  return {
    storageRoot,
    delete: deleted,
    worktrees,
    temporalHistory: "deleted",
    keep,
    digest,
  };
}

/** Every reason why the reset may not run now; empty when it may. */
export function developmentResetRefusals(
  plan: DevelopmentResetPlan,
  state: DevelopmentResetState,
): string[] {
  const refusals: string[] = [];
  if (state.openWorkflowIds.length > 0) {
    refusals.push(
      `not finished: ${state.openWorkflowIds.join(", ")}; wait for the end or cancel`,
    );
  }
  if (state.runtimeState !== "absent") {
    refusals.push("the runtime is not stopped; run development:runtime:down");
  }
  for (const worktree of plan.worktrees) {
    if (worktree.changedFiles > 0) {
      refusals.push(
        `unsaved work in ${worktree.path} (${String(worktree.changedFiles)} files); save it in a wip/ branch`,
      );
    }
  }
  return refusals;
}

/** Stored views and snapshots can be read-only; their owner may still delete them. */
function makeDirectoriesWritable(directory: string): void {
  fs.chmodSync(directory, 0o700);
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      makeDirectoriesWritable(path.join(directory, entry.name));
    }
  }
}

/**
 * Delete what an approved plan names. The Temporal history goes first: when
 * its reset fails, no file has been touched.
 */
export function applyDevelopmentReset(input: {
  readonly plan: DevelopmentResetPlan;
  readonly approvedDigest: string;
  readonly state: DevelopmentResetState;
  readonly repositoryRoot: string;
  readonly resetTemporalHistory: () => void;
}): void {
  const { plan } = input;
  if (input.approvedDigest !== plan.digest) {
    throw new Error(
      "the approved list differs from the present one; print and approve it again",
    );
  }
  const refusals = developmentResetRefusals(plan, input.state);
  if (refusals.length > 0) {
    throw new Error(`reset refused: ${refusals.join("; ")}`);
  }
  input.resetTemporalHistory();
  for (const worktree of plan.worktrees) {
    git(input.repositoryRoot, ["worktree", "remove", "--force", worktree.path]);
  }
  for (const relative of plan.delete) {
    const target = path.join(plan.storageRoot, relative);
    if (fs.lstatSync(target).isDirectory()) {
      makeDirectoriesWritable(target);
    }
    fs.rmSync(target, { recursive: true });
  }
}
