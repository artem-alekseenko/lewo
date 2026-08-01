/**
 * TA002 bootstrap probe only.
 *
 * Type-only imports confirm the pinned Temporal SDK packages resolve under
 * TypeScript. No Client, Worker, Workflow, Activity, filesystem, or network
 * side effects are introduced here.
 */
import type {} from "@temporalio/activity";
import type {} from "@temporalio/client";
import type {} from "@temporalio/worker";
import type {} from "@temporalio/workflow";

export {};
