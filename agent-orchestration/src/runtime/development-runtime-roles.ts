/**
 * Authoritative local DevelopmentRun runtime role manifest (TA020).
 *
 * Adding a mandatory Worker requires updating this manifest (and the explicit
 * DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES grouping) — not copying shell
 * startup instructions into multiple docs.
 */

import {
  DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES,
  OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES,
  TASK_QUEUES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "./task-queues.js";

/** Structured startup line emitted by every Worker after it is ready to poll. */
export const LEWO_WORKER_READY_PREFIX = "LEWO_WORKER_READY";

export type DevelopmentRuntimeRoleId =
  | "orchestration"
  | ActivityWorkerRole;

export interface DevelopmentRuntimeRoleDescriptor {
  readonly role: DevelopmentRuntimeRoleId;
  readonly taskQueue: string;
  readonly requiredForCampaign: boolean;
  readonly optional: boolean;
  /** Log-line prefix used when multiplexing child stdout/stderr. */
  readonly logPrefix: string;
  /**
   * Argv relative to the agent-orchestration package root (node entrypoint).
   * Never shell:true — argv array only.
   */
  readonly argv: readonly string[];
}

function activityRoleDescriptor(
  role: ActivityWorkerRole,
  requiredForCampaign: boolean,
): DevelopmentRuntimeRoleDescriptor {
  return {
    role,
    taskQueue: taskQueueForActivityRole(role),
    requiredForCampaign,
    optional: !requiredForCampaign,
    logPrefix: role,
    argv: ["dist/workers/run-activity-role.js", role],
  };
}

/**
 * Orchestration + core campaign Activity roles (publisher excluded).
 */
export const DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES: readonly DevelopmentRuntimeRoleDescriptor[] =
  [
    {
      role: "orchestration",
      taskQueue: TASK_QUEUES.orchestration,
      requiredForCampaign: true,
      optional: false,
      logPrefix: "orchestration",
      argv: ["dist/workers/run-orchestration.js"],
    },
    ...DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.map((role) =>
      activityRoleDescriptor(role, true),
    ),
  ];

/**
 * Optional publication Worker — only when `--with-publisher` is requested.
 */
export const OPTIONAL_PUBLICATION_RUNTIME_ROLES: readonly DevelopmentRuntimeRoleDescriptor[] =
  OPTIONAL_PUBLICATION_ACTIVITY_WORKER_ROLES.map((role) =>
    activityRoleDescriptor(role, false),
  );

/**
 * Resolve the Worker set for a local runtime start.
 */
export function resolveDevelopmentRuntimeRoles(options: {
  readonly withPublisher: boolean;
}): readonly DevelopmentRuntimeRoleDescriptor[] {
  if (options.withPublisher) {
    return [
      ...DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES,
      ...OPTIONAL_PUBLICATION_RUNTIME_ROLES,
    ];
  }
  return DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES;
}

/**
 * Build the structured ready line Workers emit (and the supervisor matches).
 */
export function formatWorkerReadyLine(input: {
  readonly role: string;
  readonly taskQueue: string;
  readonly backend?: string;
  readonly model?: string;
  readonly reasoningEffort?: string;
}): string {
  const extras: string[] = [];
  if (input.backend !== undefined && input.backend.length > 0) {
    extras.push(`backend=${input.backend}`);
  }
  if (input.model !== undefined && input.model.length > 0) {
    extras.push(`model=${input.model}`);
  }
  if (
    input.reasoningEffort !== undefined &&
    input.reasoningEffort.length > 0
  ) {
    extras.push(`reasoningEffort=${input.reasoningEffort}`);
  }
  const suffix = extras.length > 0 ? ` ${extras.join(" ")}` : "";
  return `${LEWO_WORKER_READY_PREFIX} role=${input.role} taskQueue=${input.taskQueue}${suffix}`;
}

/**
 * Parse a LEWO_WORKER_READY line. Returns null when the line is not a ready signal.
 */
export function parseWorkerReadyLine(
  line: string,
): { readonly role: string; readonly taskQueue: string } | null {
  const trimmed = line.trim();
  if (!trimmed.startsWith(LEWO_WORKER_READY_PREFIX)) {
    return null;
  }
  const roleMatch = /\brole=([^\s]+)/.exec(trimmed);
  const queueMatch = /\btaskQueue=([^\s]+)/.exec(trimmed);
  if (roleMatch === null || queueMatch === null) {
    return null;
  }
  return { role: roleMatch[1]!, taskQueue: queueMatch[1]! };
}

/**
 * Assert the campaign runtime manifest matches the authoritative core role list.
 * Used by tests to detect divergence.
 */
export function assertCampaignRuntimeManifestConsistent(): void {
  const activityRoles = DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.filter(
    (d) => d.role !== "orchestration",
  ).map((d) => d.role);
  if (
    activityRoles.length !== DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.length
  ) {
    throw new Error(
      "campaign runtime manifest activity-role count diverges from DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES",
    );
  }
  for (let i = 0; i < DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES.length; i += 1) {
    if (activityRoles[i] !== DEVELOPMENT_CAMPAIGN_ACTIVITY_WORKER_ROLES[i]) {
      throw new Error(
        `campaign runtime manifest activity-role order/content diverges at index ${i}`,
      );
    }
  }
  const orchestration = DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES.find(
    (d) => d.role === "orchestration",
  );
  if (orchestration === undefined || !orchestration.requiredForCampaign) {
    throw new Error("orchestration must be a required campaign runtime role");
  }
  for (const d of DEVELOPMENT_CAMPAIGN_RUNTIME_ROLES) {
    if (d.role === "publisher") {
      throw new Error("publisher must not appear in campaign core runtime roles");
    }
    if (!d.requiredForCampaign || d.optional) {
      throw new Error(`core role ${d.role} must be requiredForCampaign and not optional`);
    }
  }
  for (const d of OPTIONAL_PUBLICATION_RUNTIME_ROLES) {
    if (d.requiredForCampaign || !d.optional) {
      throw new Error(`publication role ${d.role} must be optional`);
    }
  }
}
