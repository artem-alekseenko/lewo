/**
 * Production TaskContextProvider backed by TA015 frozen plan/definition
 * authority (TA020).
 *
 * Derives reportTaskId ONLY from
 *   ResolvedTrustedTaskDefinition.canonical.sourceTaskId
 * after exact Git-bound definitionDigest proof.
 *
 * Never guesses reportTaskId by uppercasing taskKey (t097 ↛ "T097").
 * Never reads mutable working-tree Markdown as identity authority.
 * Never replaces planSourceRevision with branch tip.
 */

import type { AgentPolicyVersion } from "../contracts/enums.js";
import type {
  TaskContextProvider,
  TrustedTaskContext,
} from "../contracts/task-context.js";
import { decodeTrustedTaskExecutionAuthority } from "../decode/development-run.js";
import { DecodeError } from "../decode/errors.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import { isPlanAuthorityError } from "../plan/errors.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { decodeAgentReportTaskId } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";
import type { ConfigRepositoryRegistry } from "./repository-registry.js";
import { deriveTrustedTaskNamedCommands } from "./task-named-commands-authority.js";
import type { OrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";

export interface GitBoundTaskContextProviderDeps {
  readonly repositoryRegistry: ConfigRepositoryRegistry;
}

export class GitBoundTaskContextProvider implements TaskContextProvider {
  private readonly registry: ConfigRepositoryRegistry;

  constructor(deps: GitBoundTaskContextProviderDeps) {
    this.registry = deps.repositoryRegistry;
  }

  resolve(input: {
    repositoryKey: string;
    taskKey: string;
    agentPolicyVersion: AgentPolicyVersion;
    taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
    verificationAuthority?: OrdinaryChecksVerificationAuthority;
  }): TrustedTaskContext {
    if (input.taskDefinitionAuthority === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "git-bound task context requires taskDefinitionAuthority",
      );
    }

    let authority: TrustedTaskExecutionAuthority;
    try {
      authority = decodeTrustedTaskExecutionAuthority(
        input.taskDefinitionAuthority,
      );
    } catch (error) {
      if (error instanceof DecodeError) {
        failBoundary(
          "orchestration_invariant_failed",
          "task context authority decode failed",
        );
      }
      throw error;
    }

    if (authority.taskKey !== input.taskKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context authority taskKey mismatch",
      );
    }
    if (authority.sourceRepositoryKey !== input.repositoryKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context authority repositoryKey mismatch",
      );
    }

    let resolved;
    try {
      resolved = resolveExactTaskDefinitionFromAuthority(authority, {
        resolveRepositoryRoot: (key) => this.registry.resolve(key),
      });
    } catch (error) {
      if (isPlanAuthorityError(error)) {
        failBoundary(
          "orchestration_invariant_failed",
          `task context definition proof failed: ${error.code}`,
        );
      }
      throw error;
    }

    if (
      resolved.taskKey !== input.taskKey ||
      resolved.definitionDigest !== authority.definitionDigest
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context resolved definition identity mismatch",
      );
    }

    // reportTaskId comes ONLY from proven canonical sourceTaskId — never from
    // taskKey case transforms or caller-supplied fields.
    let reportTaskId;
    try {
      reportTaskId = decodeAgentReportTaskId(resolved.canonical.sourceTaskId);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        "proven sourceTaskId is not a valid AgentReportTaskId",
      );
    }

    const taskNamedCommands = [
      ...deriveTrustedTaskNamedCommands({
        repositoryKey: input.repositoryKey,
        definition: resolved.canonical,
        ...(input.verificationAuthority !== undefined
          ? { verificationAuthority: input.verificationAuthority }
          : {}),
      }),
    ];

    return {
      reportTaskId,
      taskNamedCommands,
      repositoryKey: input.repositoryKey,
      taskKey: input.taskKey,
      agentPolicyVersion: input.agentPolicyVersion,
    };
  }
}
