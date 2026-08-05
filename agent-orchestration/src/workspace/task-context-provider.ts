import type { AgentPolicyVersion } from "../contracts/enums.js";
import type {
  TaskContextProvider,
  TrustedTaskContext,
} from "../contracts/task-context.js";
import { decodeAgentReportTaskId } from "../pure/keys.js";
import { failBoundary } from "../storage/errors.js";

/**
 * In-memory / injectable task-context authority for tests and local wiring.
 * Production repository integration can supply a filesystem/config-backed
 * provider. Unknown keys fail closed — never derive reportTaskId from taskKey.
 */
export class MapTaskContextProvider implements TaskContextProvider {
  private readonly entries: ReadonlyMap<string, TrustedTaskContext>;

  constructor(entries: Iterable<TrustedTaskContext>) {
    const map = new Map<string, TrustedTaskContext>();
    for (const entry of entries) {
      const key = composeKey(entry.repositoryKey, entry.taskKey);
      if (map.has(key)) {
        failBoundary(
          "orchestration_invariant_failed",
          "duplicate task context authority entry",
        );
      }
      // Validate reportTaskId grammar at construction.
      decodeAgentReportTaskId(entry.reportTaskId);
      map.set(key, entry);
    }
    this.entries = map;
  }

  resolve(input: {
    repositoryKey: string;
    taskKey: string;
    agentPolicyVersion: AgentPolicyVersion;
  }): TrustedTaskContext {
    const key = composeKey(input.repositoryKey, input.taskKey);
    const found = this.entries.get(key);
    if (found === undefined) {
      failBoundary(
        "orchestration_invariant_failed",
        "unknown task context; refusing to guess from taskKey",
      );
    }
    if (found.agentPolicyVersion !== input.agentPolicyVersion) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context agent policy version mismatch",
      );
    }
    if (
      found.repositoryKey !== input.repositoryKey ||
      found.taskKey !== input.taskKey
    ) {
      failBoundary(
        "orchestration_invariant_failed",
        "task context identity mismatch",
      );
    }
    return {
      reportTaskId: found.reportTaskId,
      taskNamedCommands: [...found.taskNamedCommands],
      repositoryKey: found.repositoryKey,
      taskKey: found.taskKey,
      agentPolicyVersion: found.agentPolicyVersion,
    };
  }
}

/**
 * Fail-closed default when no provider is configured.
 * Production must inject an explicit TaskContextProvider.
 */
export class UnavailableTaskContextProvider implements TaskContextProvider {
  resolve(_input: {
    repositoryKey: string;
    taskKey: string;
    agentPolicyVersion: AgentPolicyVersion;
  }): TrustedTaskContext {
    failBoundary(
      "orchestration_invariant_failed",
      "task context provider unavailable",
    );
  }
}

function composeKey(repositoryKey: string, taskKey: string): string {
  return `${repositoryKey}\0${taskKey}`;
}
