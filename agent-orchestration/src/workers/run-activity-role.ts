import {
  ACTIVITY_WORKER_ROLES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "../runtime/task-queues.js";
import { loadTemporalRuntimeConfig } from "../runtime/config.js";
import { NativeConnection, Worker } from "@temporalio/worker";
import { installWorkerSignalShutdown } from "./graceful-shutdown.js";
import {
  assertWorkspaceWorkerIsActivityOnly,
  buildWorkspaceWorkerOptions,
} from "./workspace-worker-options.js";
import {
  assertExecutorWorkerIsActivityOnly,
  buildExecutorWorkerOptions,
} from "./executor-worker-options.js";
import {
  assertValidationWorkerIsActivityOnly,
  buildValidationWorkerOptions,
} from "./validation-worker-options.js";
import {
  assertReviewerWorkerIsActivityOnly,
  buildReviewerWorkerOptions,
} from "./reviewer-worker-options.js";
import {
  assertReportValidatorWorkerIsActivityOnly,
  buildReportValidatorWorkerOptions,
} from "./report-validator-worker-options.js";
import { createWorkspaceActivities } from "../workspace/activities.js";
import { loadWorkspaceRuntimeConfig } from "../workspace/config.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { WorkspaceService } from "../workspace/service.js";
import { createExecutorActivities } from "../executor/activities.js";
import { loadExecutorRuntimeConfig } from "../executor/config.js";
import { ExecutorService } from "../executor/service.js";
import { createValidationActivities } from "../validation/activities.js";
import { loadValidationRuntimeConfig } from "../validation/config.js";
import { ValidationService } from "../validation/service.js";
import { createReviewerActivities } from "../reviewer/activities.js";
import { loadReviewerRuntimeConfig } from "../reviewer/config.js";
import { assertReviewerProviderCapabilities } from "../reviewer/provider-capability.js";
import { ReviewerService } from "../reviewer/service.js";
import { createReportValidatorActivities } from "../report-validator/activities.js";
import { loadReportValidatorRuntimeConfig } from "../report-validator/config.js";
import {
  assertCommitWorkerIsActivityOnly,
  buildCommitWorkerOptions,
} from "./commit-worker-options.js";
import { createCommitActivities } from "../commit/activities.js";
import { loadCommitRuntimeConfig } from "../commit/config.js";
import { CommitService } from "../commit/service.js";

/**
 * Activity-role Worker entrypoint.
 *
 * TA007: `workspace` registers real agent-workspace Activities.
 * TA008: `executor` registers real agent-executor Activities.
 * TA009: `validation` registers real agent-validation Activities.
 * TA010: `reviewer` / `report-validator` register real Activity-only Workers.
 * TA012: `commit` registers Activity-only Git commit Worker (no Workflows).
 */
function isActivityWorkerRole(value: string): value is ActivityWorkerRole {
  return (ACTIVITY_WORKER_ROLES as readonly string[]).includes(value);
}

async function runWorkspaceWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const workspaceConfig = loadWorkspaceRuntimeConfig();
  const service = new WorkspaceService({
    storageRoot: workspaceConfig.storageRoot,
    repositoryRegistry: new ConfigRepositoryRegistry(workspaceConfig),
  });
  const activities = createWorkspaceActivities(service);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildWorkspaceWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertWorkspaceWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `workspace worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("workspace")}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runExecutorWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const executorConfig = loadExecutorRuntimeConfig();
  const service = new ExecutorService({ config: executorConfig });
  const activities = createExecutorActivities(service);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildExecutorWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertExecutorWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `executor worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("executor")} backend=${executorConfig.backend}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runValidationWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const validationConfig = loadValidationRuntimeConfig();
  const service = new ValidationService({ config: validationConfig });
  const activities = createValidationActivities(service);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildValidationWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertValidationWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `validation worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("validation")}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runReviewerWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const reviewerConfig = loadReviewerRuntimeConfig();
  // Fail closed before accepting Activities if provider cannot prove
  // the required read-only reviewer mode.
  assertReviewerProviderCapabilities(reviewerConfig);
  const service = new ReviewerService({ config: reviewerConfig });
  const activities = createReviewerActivities(service);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildReviewerWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertReviewerWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `reviewer worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("reviewer")} backend=${reviewerConfig.backend}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runReportValidatorWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const reportValidatorConfig = loadReportValidatorRuntimeConfig();
  const activities = createReportValidatorActivities(reportValidatorConfig);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildReportValidatorWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertReportValidatorWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `report-validator worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("report-validator")}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}


async function runCommitWorker(): Promise<void> {
  const temporal = loadTemporalRuntimeConfig();
  const commitConfig = loadCommitRuntimeConfig();
  const service = new CommitService({ config: commitConfig });
  const activities = createCommitActivities(service);

  const connection = await NativeConnection.connect({
    address: temporal.address,
  });
  const workerOptions = buildCommitWorkerOptions({
    connection,
    namespace: temporal.namespace,
    activities,
  });
  assertCommitWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `commit worker listening namespace=${temporal.namespace} address=${temporal.address} taskQueue=${taskQueueForActivityRole("commit")}`,
  );

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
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

  if (roleArg === "workspace") {
    runWorkspaceWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "workspace worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  if (roleArg === "executor") {
    runExecutorWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "executor worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  if (roleArg === "validation") {
    runValidationWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "validation worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  if (roleArg === "reviewer") {
    runReviewerWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "reviewer worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  if (roleArg === "report-validator") {
    runReportValidatorWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error
          ? error.message
          : "report-validator worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  if (roleArg === "commit") {
    runCommitWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "commit worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  const _exhaustive: never = roleArg;
  void _exhaustive;
}

main(process.argv);
