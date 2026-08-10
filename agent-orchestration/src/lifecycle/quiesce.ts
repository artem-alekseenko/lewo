/**
 * Fail-closed backup quiesce state machine (TA013.3).
 * Capture prior-active services; stop; prove stopped; restore only prior-active.
 */

export interface QuiesceUnitState {
  readonly unit: string;
  readonly wasActive: boolean;
}

export type QuiesceResult =
  | { ok: true; units: readonly QuiesceUnitState[] }
  | { ok: false; reason: string; units: readonly QuiesceUnitState[] };

export interface ServiceController {
  isActive(unit: string): boolean;
  stop(unit: string): { ok: boolean; error?: string };
  start(unit: string): { ok: boolean; error?: string };
  sleepMs?(ms: number): void;
}

export function captureServiceState(
  controller: ServiceController,
  units: readonly string[],
): QuiesceUnitState[] {
  return units.map((unit) => ({
    unit,
    wasActive: controller.isActive(unit),
  }));
}

/**
 * Stop units and prove they are inactive before the deadline.
 * systemctl stop returning an error does NOT imply success — we always prove.
 */
export function quiesceUnits(input: {
  controller: ServiceController;
  units: readonly string[];
  deadlineMs: number;
  pollMs?: number;
}): QuiesceResult {
  const captured = captureServiceState(input.controller, input.units);
  const poll = input.pollMs ?? 1000;
  for (const u of input.units) {
    const stop = input.controller.stop(u);
    // Ignore stop.ok — prove via isActive after deadline.
    void stop;
  }
  const started = Date.now();
  const sleep = input.controller.sleepMs ?? ((ms: number) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      /* busy wait only in tests with tiny deadlines */
    }
  });
  while (Date.now() - started < input.deadlineMs) {
    if (input.units.every((u) => !input.controller.isActive(u))) {
      return { ok: true, units: captured };
    }
    sleep(Math.min(poll, input.deadlineMs));
  }
  const stillActive = input.units.filter((u) => input.controller.isActive(u));
  if (stillActive.length > 0) {
    return {
      ok: false,
      reason: `quiesce timeout; still active: ${stillActive.join(",")}`,
      units: captured,
    };
  }
  return { ok: true, units: captured };
}

/**
 * Restore exactly the services that were active before quiesce.
 * Do not start a previously inactive Worker/Temporal layer.
 */
export function restorePriorActiveServices(input: {
  controller: ServiceController;
  units: readonly QuiesceUnitState[];
}): { ok: true } | { ok: false; reason: string } {
  for (const u of input.units) {
    if (!u.wasActive) continue;
    const r = input.controller.start(u.unit);
    if (!r.ok) {
      return {
        ok: false,
        reason: `failed to restore ${u.unit}: ${r.error ?? "start failed"}`,
      };
    }
  }
  return { ok: true };
}

/** RPO schedule bound: max interval between OnCalendar ticks + jitter. */
export function backupScheduleSatisfiesRpo(input: {
  calendarIntervalHours: number;
  randomizedDelaySec: number;
  rpoHours: number;
}): { ok: true; maxGapHours: number } | { ok: false; maxGapHours: number } {
  const maxGapHours =
    input.calendarIntervalHours + input.randomizedDelaySec / 3600;
  if (maxGapHours > input.rpoHours) {
    return { ok: false, maxGapHours };
  }
  return { ok: true, maxGapHours };
}
