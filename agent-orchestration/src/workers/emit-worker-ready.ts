/**
 * Structured Worker startup readiness signal for the local runtime supervisor.
 *
 * Emitted after Worker.create + listening log, before worker.run() blocks.
 * The supervisor matches this line — not arbitrary sleep delays.
 */

import { formatWorkerReadyLine } from "../runtime/development-runtime-roles.js";

export function emitWorkerReady(input: {
  readonly role: string;
  readonly taskQueue: string;
  readonly backend?: string;
  readonly model?: string;
  readonly reasoningEffort?: string;
}): void {
  // stderr: Worker "listening" logs already use stderr; keep ready on the same stream.
  console.error(formatWorkerReadyLine(input));
}
