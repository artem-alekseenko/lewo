import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../../storage/errors.js";
import {
  ensureReviewerCodexHome,
  LEWO_REVIEWER_PERMISSION_PROFILE,
} from "../codex-filesystem-policy.js";
import type {
  BuildReviewerInvocationInput,
  ReviewerProvider,
  ReviewerProviderInvocation,
} from "./types.js";
import { buildChildEnvironment } from "./types.js";

/**
 * Codex CLI reviewer adapter (TA010).
 *
 * Uses the sealed `lewo-reviewer` permission profile (exact readable-root):
 *   - `:root` deny
 *   - `:minimal` read (runtime tools)
 *   - workspace root (trusted reviewer view) read
 *   - sandbox network disabled (no arbitrary model-tool egress)
 *   - `web_search = "disabled"`
 *
 * Intentionally does NOT pass legacy `--sandbox read-only`, which permits
 * reading the entire host filesystem.
 *
 *   CODEX_HOME=<sealed> codex exec --json --color never --ephemeral
 *     --skip-git-repo-check -c default_permissions="lewo-reviewer"
 *     -C <reviewer-view> -o <output> -- <prompt>
 */
export class CodexReviewerProvider implements ReviewerProvider {
  readonly backend = "codex" as const;

  buildInvocation(
    input: BuildReviewerInvocationInput,
  ): ReviewerProviderInvocation {
    if (input.instruction.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        "reviewer instruction must be non-empty",
      );
    }

    const sealed = ensureReviewerCodexHome({
      providerStateRoot: input.config.capabilities.reviewerProviderStateRoot,
      codexExecutable: input.config.codexExecutable,
      parentEnv: input.parentEnv,
    });

    const args: string[] = [
      "exec",
      "--json",
      "--color",
      "never",
      "--ephemeral",
      "--skip-git-repo-check",
      // Defense-in-depth: explicit trusted override matching sealed CODEX_HOME.
      "-c",
      `default_permissions="${LEWO_REVIEWER_PERMISSION_PROFILE}"`,
    ];
    if (input.config.codexModel !== undefined) {
      args.push("-m", input.config.codexModel);
    }
    if (input.config.reasoningEffort !== undefined) {
      args.push(
        "-c",
        `model_reasoning_effort=${JSON.stringify(input.config.reasoningEffort)}`,
      );
    }
    args.push("-C", input.snapshotAbsPath);
    args.push("-o", input.outputLastMessagePath);
    args.push("--", input.instruction);

    assertLewoReviewerCodexArgs(args);
    assertSealedCodexHome(sealed.codexHomeAbs);

    const env = {
      ...buildChildEnvironment(input.parentEnv),
      CODEX_HOME: sealed.codexHomeAbs,
    };

    return {
      backend: "codex",
      executable: input.config.codexExecutable,
      args,
      cwd: input.snapshotAbsPath,
      env,
      outputLastMessagePath: input.outputLastMessagePath,
    };
  }
}

function assertLewoReviewerCodexArgs(args: readonly string[]): void {
  // Legacy full-disk-read sandbox mode must not appear.
  const sandboxIdx = args.indexOf("--sandbox");
  if (sandboxIdx >= 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Codex invocation must not use legacy --sandbox; sealed permission profile is required",
    );
  }
  if (
    args.includes("workspace-write") ||
    args.includes("danger-full-access") ||
    args.includes("--dangerously-bypass-approvals-and-sandbox") ||
    args.includes("--force")
  ) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Codex invocation must not enable writable/bypass sandbox modes",
    );
  }
  const configIdx = args.indexOf("-c");
  const expected = `default_permissions="${LEWO_REVIEWER_PERMISSION_PROFILE}"`;
  if (configIdx < 0 || args[configIdx + 1] !== expected) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer Codex invocation must select sealed lewo-reviewer permissions via -c",
    );
  }
}

function assertSealedCodexHome(codexHomeAbs: string): void {
  const configAbs = path.join(codexHomeAbs, "config.toml");
  let text: string;
  try {
    text = fs.readFileSync(configAbs, "utf8");
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home config missing",
    );
  }
  if (!text.includes(`default_permissions = "${LEWO_REVIEWER_PERMISSION_PROFILE}"`)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home lacks lewo-reviewer default_permissions",
    );
  }
  if (text.includes("sandbox_mode")) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home must not set legacy sandbox_mode",
    );
  }
  if (!text.includes('web_search = "disabled"')) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home must disable web_search",
    );
  }
  const networkSection = `[permissions.${LEWO_REVIEWER_PERMISSION_PROFILE}.network]`;
  const networkIdx = text.indexOf(networkSection);
  if (networkIdx < 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home lacks lewo-reviewer network section",
    );
  }
  const afterNetwork = text.slice(networkIdx + networkSection.length);
  const nextSection = afterNetwork.search(/\n\[/);
  const networkBody =
    nextSection >= 0 ? afterNetwork.slice(0, nextSection) : afterNetwork;
  if (!/^\s*enabled\s*=\s*false\s*$/m.test(networkBody)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home must disable lewo-reviewer sandbox network",
    );
  }
  if (/\benabled\s*=\s*true\b/.test(networkBody) || /\*\s*=/.test(networkBody)) {
    failBoundary(
      "orchestration_invariant_failed",
      "reviewer sealed Codex home must not enable sandbox network or wildcard domain allows",
    );
  }
}
