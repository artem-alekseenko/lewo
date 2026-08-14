/**
 * Test-only Workflow bundle for TA018 trusted Client gate probes.
 *
 * Two distinct fixtures:
 *
 * 1. `DevelopmentRunWorkflow` — registered under the production Temporal
 *    Workflow Type name so Client provenance (type + task queue) can be
 *    exercised without the full TA017 campaign harness. This is provenance
 *    binding evidence only — not production DevelopmentRun behavioral coverage.
 *
 * 2. `Ta018SeedDevelopmentRunResultWorkflow` / `Ta018HangForeverWorkflow` —
 *    deliberately different Workflow Types used to prove the Client rejects
 *    synthetic executions that occupy a DevelopmentRun-shaped Workflow ID.
 *
 * Production Workflow API / dist/workflows bundle are unchanged.
 */

import { condition } from "@temporalio/workflow";

/**
 * Test-only stub under the canonical Temporal Workflow Type
 * `DevelopmentRunWorkflow`. Returns the supplied payload immediately.
 *
 * Use only for Client provenance / result-semantics gate tests. Do not treat
 * as evidence of production DevelopmentRunWorkflow campaign behavior.
 */
export async function DevelopmentRunWorkflow(
  result: unknown,
): Promise<unknown> {
  return result;
}

/**
 * Immediately completes with the supplied payload under a non-production
 * Workflow Type — security regression fixture for wrong-type rejection.
 */
export async function Ta018SeedDevelopmentRunResultWorkflow(
  result: unknown,
): Promise<unknown> {
  return result;
}

/**
 * Remains RUNNING until cancelled/terminated — for open-source rejection tests.
 */
export async function Ta018HangForeverWorkflow(): Promise<unknown> {
  await condition(() => false);
  return null;
}
