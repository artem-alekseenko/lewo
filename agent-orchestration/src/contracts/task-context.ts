import type { AgentPolicyVersion } from "./enums.js";
import type {
  AgentReportTaskId,
  ExecutionScopeKey,
} from "./identifiers.js";
import type { TrustedTaskExecutionAuthority } from "../plan/execution-authority.js";
import type { OrdinaryChecksVerificationAuthority } from "../plan/verification-authority.js";

/**
 * Trusted task-context Activity input.
 * Caller-controlled RunTaskInput must not carry reportTaskId / named commands /
 * numeric budgets — those come from repository/config authority via this seam.
 *
 * `taskDefinitionAuthority` is the compact TA015 binding already verified for
 * the RunTask. Production GitBoundTaskContextProvider requires it and re-proves
 * the definition against immutable Git before returning TrustedTaskContext.
 * Do not supply reportTaskId / sourceTaskId / definition text / parallel digests.
 */
export interface LoadTaskContextInput {
  repositoryKey: string;
  taskKey: string;
  executionScopeKey: ExecutionScopeKey;
  requestCorrelationId: string;
  agentPolicyVersion: AgentPolicyVersion;
  /** Compact frozen-definition authority (required for production GitBound provider). */
  taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
  /** Campaign-frozen ordinary-checks authority. Absent on legacy campaigns. */
  verificationAuthority?: OrdinaryChecksVerificationAuthority;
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
    taskDefinitionAuthority?: TrustedTaskExecutionAuthority;
    verificationAuthority?: OrdinaryChecksVerificationAuthority;
  }): TrustedTaskContext;
}
