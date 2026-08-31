import type { ReviewerBackend, ReviewerRuntimeConfig } from "../config.js";
import { buildChildEnvironment } from "../../executor/providers/types.js";

export interface ReviewerProviderInvocation {
  backend: ReviewerBackend;
  executable: string;
  args: readonly string[];
  cwd: string;
  env: NodeJS.ProcessEnv;
  /**
   * Absolute path where the host CLI writes the final review message
   * (outside model-writable sandbox semantics). Trusted code reads this.
   */
  outputLastMessagePath: string;
}

export interface BuildReviewerInvocationInput {
  /**
   * Sealed reviewer view root (`subject-index.json` + `subject-data/` +
   * `evidence/`) — never an executor worktree or ArtifactStore directory.
   * Provider cwd / -C / --workspace. Product original pathnames are not
   * physical workspace paths.
   */
  snapshotAbsPath: string;
  instruction: string;
  config: ReviewerRuntimeConfig;
  parentEnv: NodeJS.ProcessEnv;
  /** Temp file for Codex/Cursor host-side last-message capture. */
  outputLastMessagePath: string;
}

/**
 * Reviewer model provider abstraction.
 * May influence only process argv/env/cwd for untrusted review bytes —
 * never trusted envelope provenance.
 */
export interface ReviewerProvider {
  readonly backend: ReviewerBackend;
  buildInvocation(
    input: BuildReviewerInvocationInput,
  ): ReviewerProviderInvocation;
}

export { buildChildEnvironment };
