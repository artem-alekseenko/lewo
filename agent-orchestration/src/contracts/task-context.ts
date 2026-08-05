import type { AgentPolicyVersion } from "./enums.js";
import type {
  AgentReportTaskId,
  ExecutionScopeKey,
} from "./identifiers.js";

/**
 * Trusted task-context Activity input.
 * Caller-controlled RunTaskInput must not carry reportTaskId / named commands /
 * numeric budgets — those come from repository/config authority via this seam.
 */
export interface LoadTaskContextInput {
  repositoryKey: string;
  taskKey: string;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  agentPolicyVersion: AgentPolicyVersion;
}

/**
 * Narrow trusted task metadata for Workflow. Must not contain filesystem paths,
 * secrets, repository contents, LLM prompts, or full task documents.
 */
export interface TrustedTaskContext {
  reportTaskId: AgentReportTaskId;
  taskNamedCommands: readonly string[];
  repositoryKey: string;
  taskKey: string;
  agentPolicyVersion: AgentPolicyVersion;
}

/**
 * Injectable resolver for production repository integration and tests.
 * Unknown / ambiguous task context MUST fail closed (never guess from taskKey).
 */
export interface TaskContextProvider {
  resolve(input: {
    repositoryKey: string;
    taskKey: string;
    agentPolicyVersion: AgentPolicyVersion;
  }): TrustedTaskContext;
}
