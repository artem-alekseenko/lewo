import {
  ACTIVITY_WORKER_ROLES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "../runtime/task-queues.js";

/**
 * Future activity-role Worker entrypoint.
 *
 * Role Activities are not implemented yet (TA006+). An empty activity-only
 * Worker is not a meaningful configuration here (SDK would register nothing
 * useful), so this entrypoint fails fast instead of registering fake/no-op
 * Activities.
 */
function isActivityWorkerRole(value: string): value is ActivityWorkerRole {
  return (ACTIVITY_WORKER_ROLES as readonly string[]).includes(value);
}

function main(argv: string[]): void {
  const roleArg = argv[2];
  if (roleArg === undefined || !isActivityWorkerRole(roleArg)) {
    console.error(
      `usage: node dist/workers/run-activity-role.js <${ACTIVITY_WORKER_ROLES.join("|")}>`,
    );
    process.exitCode = 2;
    return;
  }

  const taskQueue = taskQueueForActivityRole(roleArg);
  console.error(
    `role activities not implemented (role=${roleArg} taskQueue=${taskQueue})`,
  );
  process.exitCode = 1;
}

main(process.argv);
