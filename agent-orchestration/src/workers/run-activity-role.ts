import {
  ACTIVITY_WORKER_ROLES,
  taskQueueForActivityRole,
  type ActivityWorkerRole,
} from "../runtime/task-queues.js";
import {
  buildNativeConnectionConnectOptions,
  loadTemporalConnectionConfig,
} from "../runtime/temporal-connection.js";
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
import { GitBoundTaskContextProvider } from "../workspace/git-bound-task-context-provider.js";
import { ConfigRepositoryRegistry } from "../workspace/repository-registry.js";
import { WorkspaceService } from "../workspace/service.js";
import { createPlanActivities } from "../plan/activities.js";
import { resolveExactTaskDefinitionFromAuthority } from "../plan/resolve-from-authority.js";
import { preflightTaskEnvironment } from "../workspace/task-environment-preflight.js";
import { createExecutorActivities } from "../executor/activities.js";
import { loadExecutorRuntimeConfig } from "../executor/config.js";
import { ExecutorService, executorRequestedModel } from "../executor/service.js";
import { assertClaudeExecutorSandboxDependencies } from "../executor/providers/index.js";
import { createValidationActivities } from "../validation/activities.js";
import { loadValidationRuntimeConfig } from "../validation/config.js";
import { ValidationService } from "../validation/service.js";
import { createReviewerActivities } from "../reviewer/activities.js";
import { loadReviewerRuntimeConfig, reviewerRequestedModel } from "../reviewer/config.js";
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
import {
  assertPublisherWorkerIsActivityOnly,
  buildPublisherWorkerOptions,
} from "./publisher-worker-options.js";
import { createPublicationActivities } from "../publication/activities.js";
import { loadPublisherRuntimeConfig } from "../publication/config.js";
import { PublicationService } from "../publication/service.js";
import { emitWorkerReady } from "./emit-worker-ready.js";

/**
 * Activity-role Worker entrypoint.
 *
 * TA013.1: all roles use the shared Temporal connection factory (mTLS in
 * production). Role filesystem capabilities are loaded fail-closed before
 * Worker.create / polling.
 */
function isActivityWorkerRole(value: string): value is ActivityWorkerRole {
  return (ACTIVITY_WORKER_ROLES as readonly string[]).includes(value);
}

async function connectTemporal(): Promise<{
  connection: NativeConnection;
  address: string;
  namespace: string;
  mode: string;
}> {
  const temporal = loadTemporalConnectionConfig();
  const connection = await NativeConnection.connect(
    buildNativeConnectionConnectOptions(temporal),
  );
  return {
    connection,
    address: temporal.address,
    namespace: temporal.namespace,
    mode: temporal.mode,
  };
}

async function runWorkspaceWorker(): Promise<void> {
  const workspaceConfig = loadWorkspaceRuntimeConfig();
  const repositoryRegistry = new ConfigRepositoryRegistry(
    workspaceConfig.capabilities.repository,
  );
  // Production: Git-bound TA015 authority. Default remains fail-closed
  // UnavailableTaskContextProvider when no provider is injected (tests).
  const taskContextProvider = new GitBoundTaskContextProvider({
    repositoryRegistry,
  });
  const service = new WorkspaceService({
    capabilities: workspaceConfig.capabilities,
    repositoryRegistry,
    taskContextProvider,
  });
  const activities = {
    ...createWorkspaceActivities(service, async (input, task, cancellationSignal) => {
      if (input.repositoryKey !== "lewo" || input.taskDefinitionAuthority === undefined) return;
      const resolveRepositoryRoot = (key: string) => repositoryRegistry.resolve(key);
      const definition = resolveExactTaskDefinitionFromAuthority(input.taskDefinitionAuthority, {
        resolveRepositoryRoot,
      });
      await preflightTaskEnvironment({
        repositoryRoot: resolveRepositoryRoot(input.repositoryKey),
        instruction: definition.canonical.instruction,
        taskNamedCommands: task.taskNamedCommands,
        cancellationSignal,
      });
    }),
    ...createPlanActivities(repositoryRegistry),
  };
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildWorkspaceWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertWorkspaceWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `workspace worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("workspace")} mode=${mode}`,
  );
  emitWorkerReady({
    role: "workspace",
    taskQueue: taskQueueForActivityRole("workspace"),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runExecutorWorker(): Promise<void> {
  const executorConfig = loadExecutorRuntimeConfig();
  if (executorConfig.backend === "claude") {
    assertClaudeExecutorSandboxDependencies();
  }
  const service = new ExecutorService({ config: executorConfig });
  const activities = createExecutorActivities(service);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildExecutorWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertExecutorWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  const executorModel = executorRequestedModel(executorConfig);
  console.error(
    `executor worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("executor")} backend=${executorConfig.backend} model=${executorModel ?? "unset"} reasoningEffort=${executorConfig.reasoningEffort ?? "unset"} mode=${mode}`,
  );
  emitWorkerReady({
    role: "executor",
    taskQueue: taskQueueForActivityRole("executor"),
    backend: executorConfig.backend,
    ...(executorModel !== undefined ? { model: executorModel } : {}),
    ...(executorConfig.reasoningEffort !== undefined
      ? { reasoningEffort: executorConfig.reasoningEffort }
      : {}),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runValidationWorker(): Promise<void> {
  const validationConfig = loadValidationRuntimeConfig();
  const service = new ValidationService({ config: validationConfig });
  const activities = createValidationActivities(service);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildValidationWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertValidationWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `validation worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("validation")} mode=${mode}`,
  );
  emitWorkerReady({
    role: "validation",
    taskQueue: taskQueueForActivityRole("validation"),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runReviewerWorker(): Promise<void> {
  const reviewerConfig = loadReviewerRuntimeConfig();
  assertReviewerProviderCapabilities(reviewerConfig);
  const service = new ReviewerService({ config: reviewerConfig });
  const activities = createReviewerActivities(service);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildReviewerWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertReviewerWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  const reviewerModel = reviewerRequestedModel(reviewerConfig);
  console.error(
    `reviewer worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("reviewer")} backend=${reviewerConfig.backend} model=${reviewerModel ?? "unset"} reasoningEffort=${reviewerConfig.reasoningEffort ?? "unset"} mode=${mode}`,
  );
  emitWorkerReady({
    role: "reviewer",
    taskQueue: taskQueueForActivityRole("reviewer"),
    backend: reviewerConfig.backend,
    ...(reviewerModel !== undefined ? { model: reviewerModel } : {}),
    ...(reviewerConfig.reasoningEffort !== undefined
      ? { reasoningEffort: reviewerConfig.reasoningEffort }
      : {}),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runReportValidatorWorker(): Promise<void> {
  const reportValidatorConfig = loadReportValidatorRuntimeConfig();
  const activities = createReportValidatorActivities(reportValidatorConfig);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildReportValidatorWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertReportValidatorWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `report-validator worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("report-validator")} mode=${mode}`,
  );
  emitWorkerReady({
    role: "report-validator",
    taskQueue: taskQueueForActivityRole("report-validator"),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runCommitWorker(): Promise<void> {
  const commitConfig = loadCommitRuntimeConfig();
  const service = new CommitService({ config: commitConfig });
  const activities = createCommitActivities(service);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildCommitWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertCommitWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `commit worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("commit")} mode=${mode}`,
  );
  emitWorkerReady({
    role: "commit",
    taskQueue: taskQueueForActivityRole("commit"),
  });

  try {
    await worker.run();
  } finally {
    await connection.close();
  }
}

async function runPublisherWorker(): Promise<void> {
  const publisherConfig = loadPublisherRuntimeConfig();
  const service = new PublicationService({ config: publisherConfig });
  const activities = createPublicationActivities(service);
  const { connection, address, namespace, mode } = await connectTemporal();
  const workerOptions = buildPublisherWorkerOptions({
    connection,
    namespace,
    activities,
  });
  assertPublisherWorkerIsActivityOnly(workerOptions);

  const worker = await Worker.create(workerOptions);
  installWorkerSignalShutdown(worker);

  console.error(
    `publisher worker listening namespace=${namespace} address=${address} taskQueue=${taskQueueForActivityRole("publisher")} mode=${mode}`,
  );
  emitWorkerReady({
    role: "publisher",
    taskQueue: taskQueueForActivityRole("publisher"),
  });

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

  if (roleArg === "publisher") {
    runPublisherWorker().catch((error: unknown) => {
      console.error(
        error instanceof Error ? error.message : "publisher worker failed",
      );
      process.exitCode = 1;
    });
    return;
  }

  const _exhaustive: never = roleArg;
  void _exhaustive;
}

main(process.argv);
