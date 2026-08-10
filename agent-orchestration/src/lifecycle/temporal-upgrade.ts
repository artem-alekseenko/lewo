/**
 * Controlled Temporal Server / schema upgrade path validation (TA013.3).
 *
 * Does NOT upgrade away from the accepted pin by default.
 * Operator must supply explicit current + target.
 * No automatic schema downgrade. No PostgreSQL major upgrade.
 *
 * Preferred production model (single-VPS): one invocation upgrades exactly
 *   - patch within current minor, OR
 *   - current minor → next minor only.
 * Targets beyond one minor are rejected; operator runs verify between hops.
 *
 * Canonical runtime image authority is the Compose-consumed env file
 * (LEWO_TEMPORAL_SERVER_IMAGE_REF / LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE), never an
 * ignored side file. Admin-tools must be digest-pinned.
 */

export interface TemporalVersion {
  readonly major: number;
  readonly minor: number;
  readonly patch: number;
}

export function parseTemporalVersion(raw: string): TemporalVersion {
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(raw.trim());
  if (!m) {
    throw new Error(`invalid Temporal version: ${raw}`);
  }
  return {
    major: Number(m[1]),
    minor: Number(m[2]),
    patch: Number(m[3]),
  };
}

export function formatTemporalVersion(v: TemporalVersion): string {
  return `${v.major}.${v.minor}.${v.patch}`;
}

export interface UpgradeHopPlan {
  readonly version: string;
  readonly serverImageRef: string;
  readonly adminToolsImageRef: string;
}

export type UpgradeStepDecision =
  | { ok: true; steps: string[]; hops: UpgradeHopPlan[] }
  | { ok: false; reason: string };

function versionLess(a: TemporalVersion, b: TemporalVersion): boolean {
  if (a.major !== b.major) return a.major < b.major;
  if (a.minor !== b.minor) return a.minor < b.minor;
  return a.patch < b.patch;
}

function assertDigestPinnedAdminTools(image: string): string | null {
  if (!image || image === "latest") {
    return "admin-tools image must be immutable (no latest)";
  }
  if (
    !/@sha256:[0-9a-f]{64}$/i.test(image) &&
    !/^sha256:[0-9a-f]{64}$/i.test(image)
  ) {
    return "admin-tools image must be digest-pinned (@sha256:…)";
  }
  return null;
}

/**
 * Plan a single-hop upgrade (patch or +1 minor). Rejects multi-minor targets.
 *
 * Contract: one invocation = one patch/minor hop. Multi-hop plans are rejected;
 * operators run separate verified invocations (1.31→1.32, then 1.32→1.33).
 */
export function planTemporalUpgradePath(input: {
  observedCurrent: string;
  declaredCurrent: string;
  target: string;
  /** Required for executable upgrades: images for the single hop. */
  targetServerImageRef?: string;
  targetAdminToolsImageRef?: string;
}): UpgradeStepDecision {
  if (input.observedCurrent !== input.declaredCurrent) {
    return {
      ok: false,
      reason: `observed-current ${input.observedCurrent} != declared ${input.declaredCurrent}`,
    };
  }
  let current: TemporalVersion;
  let target: TemporalVersion;
  try {
    current = parseTemporalVersion(input.declaredCurrent);
    target = parseTemporalVersion(input.target);
  } catch (e) {
    return {
      ok: false,
      reason: e instanceof Error ? e.message : "version parse failed",
    };
  }

  if (current.major !== target.major) {
    return {
      ok: false,
      reason: "major-version Temporal upgrades require explicit multi-phase plan",
    };
  }

  if (
    current.major === target.major &&
    current.minor === target.minor &&
    current.patch === target.patch
  ) {
    return { ok: false, reason: "target equals current" };
  }

  if (versionLess(target, current)) {
    return {
      ok: false,
      reason: "downgrade refused; use database restore for incompatible rollback",
    };
  }

  // Single-hop only: reject targets beyond one minor.
  if (target.minor > current.minor + 1) {
    return {
      ok: false,
      reason: `target ${input.target} is more than one minor ahead of ${input.declaredCurrent}; upgrade one minor at a time (verify between hops)`,
    };
  }
  if (target.minor !== current.minor && target.minor !== current.minor + 1) {
    return {
      ok: false,
      reason: "target minor must equal current or current+1",
    };
  }

  if (!input.targetServerImageRef || !input.targetAdminToolsImageRef) {
    // Planning-only path (version gating without executable images).
    return {
      ok: true,
      steps: [formatTemporalVersion(target)],
      hops: [],
    };
  }

  if (!/^sha256:[0-9a-f]{64}$/.test(input.targetServerImageRef)) {
    return {
      ok: false,
      reason: "target server image must be sha256 digest Id",
    };
  }
  const adminErr = assertDigestPinnedAdminTools(input.targetAdminToolsImageRef);
  if (adminErr) {
    return { ok: false, reason: adminErr };
  }

  const hop: UpgradeHopPlan = {
    version: formatTemporalVersion(target),
    serverImageRef: input.targetServerImageRef,
    adminToolsImageRef: input.targetAdminToolsImageRef,
  };
  return { ok: true, steps: [hop.version], hops: [hop] };
}

export type UpgradePhase =
  | "precheck"
  | "fresh_backup"
  | "schema_core"
  | "schema_visibility"
  | "binary_switch"
  | "readiness"
  | "done";

export interface UpgradePhaseGate {
  readonly phase: UpgradePhase;
  readonly allowed: boolean;
  readonly reason: string;
}

export function nextUpgradePhase(input: {
  completed: readonly UpgradePhase[];
  freshBackupOk: boolean;
  schemaCoreOk: boolean;
  schemaVisibilityOk: boolean;
  binarySwitched: boolean;
  readinessOk: boolean;
}): UpgradePhaseGate {
  const done = new Set(input.completed);
  if (!done.has("precheck")) {
    return { phase: "precheck", allowed: true, reason: "start precheck" };
  }
  if (!done.has("fresh_backup")) {
    if (!input.freshBackupOk) {
      return {
        phase: "fresh_backup",
        allowed: false,
        reason: "missing fresh backup blocks upgrade",
      };
    }
    return {
      phase: "fresh_backup",
      allowed: true,
      reason: "fresh backup verified",
    };
  }
  if (!done.has("schema_core")) {
    return {
      phase: "schema_core",
      allowed: true,
      reason: "schema core before binary",
    };
  }
  if (!done.has("schema_visibility")) {
    if (!input.schemaCoreOk) {
      return {
        phase: "schema_visibility",
        allowed: false,
        reason: "schema core failure prevents progression",
      };
    }
    return {
      phase: "schema_visibility",
      allowed: true,
      reason: "schema visibility before binary",
    };
  }
  if (!done.has("binary_switch")) {
    if (!input.schemaCoreOk || !input.schemaVisibilityOk) {
      return {
        phase: "binary_switch",
        allowed: false,
        reason: "schema failure prevents binary switch",
      };
    }
    return {
      phase: "binary_switch",
      allowed: true,
      reason: "schemas applied; binary switch allowed",
    };
  }
  if (!done.has("readiness")) {
    if (!input.binarySwitched) {
      return {
        phase: "readiness",
        allowed: false,
        reason: "binary not switched",
      };
    }
    if (!input.readinessOk) {
      return {
        phase: "readiness",
        allowed: false,
        reason: "health failure stops progression",
      };
    }
    return { phase: "readiness", allowed: true, reason: "readiness ok" };
  }
  return { phase: "done", allowed: true, reason: "upgrade complete" };
}

export function refuseSchemaDowngrade(): never {
  throw new Error(
    "automatic schema downgrade is forbidden; restore Temporal DB from pre-upgrade backup",
  );
}

export function refusePostgresMajorUpgrade(input: {
  observedMajor: number;
  targetMajor: number;
}): void {
  if (input.targetMajor !== input.observedMajor) {
    throw new Error(
      `PostgreSQL major upgrade ${input.observedMajor}→${input.targetMajor} is not part of Temporal server upgrade; fail closed`,
    );
  }
}

/**
 * Binary rollback may keep a newer schema only when an explicit compatibility
 * rule for that transition is established; otherwise require full DB restore.
 */
export function binaryRollbackRequiresDbRestore(input: {
  compatibilityEstablished: boolean;
}): boolean {
  return !input.compatibilityEstablished;
}

export const RUNTIME_IMAGE_ENV_KEYS = {
  server: "LEWO_TEMPORAL_SERVER_IMAGE_REF",
  adminTools: "LEWO_TEMPORAL_ADMIN_TOOLS_IMAGE",
} as const;

/**
 * Prove observed running image equals the intended target before recording
 * upgrade success.
 */
export function assertRunningImageIsTarget(input: {
  observedImageId: string;
  targetImageId: string;
}): { ok: true } | { ok: false; reason: string } {
  if (!/^sha256:[0-9a-f]{64}$/.test(input.targetImageId)) {
    return { ok: false, reason: "target image must be sha256 digest Id" };
  }
  if (!input.observedImageId || input.observedImageId !== input.targetImageId) {
    return {
      ok: false,
      reason: `running image ${input.observedImageId || "<empty>"} != target ${input.targetImageId}`,
    };
  }
  return { ok: true };
}

export function formatRuntimeImagesEnv(input: {
  serverImageRef: string;
  adminToolsImage: string;
}): string {
  if (!/^sha256:[0-9a-f]{64}$/.test(input.serverImageRef)) {
    throw new Error("server image must be sha256 digest Id");
  }
  const adminErr = assertDigestPinnedAdminTools(input.adminToolsImage);
  if (adminErr) {
    throw new Error(adminErr);
  }
  return [
    `${RUNTIME_IMAGE_ENV_KEYS.server}=${input.serverImageRef}`,
    `${RUNTIME_IMAGE_ENV_KEYS.adminTools}=${input.adminToolsImage}`,
    "",
  ].join("\n");
}

export function parseRuntimeImagesEnv(raw: string): {
  serverImageRef: string;
  adminToolsImage: string;
} {
  const map = new Map<string, string>();
  for (const line of raw.split("\n")) {
    const t = line.trim();
    if (!t || t.startsWith("#")) continue;
    const i = t.indexOf("=");
    if (i < 0) continue;
    map.set(t.slice(0, i), t.slice(i + 1));
  }
  const server = map.get(RUNTIME_IMAGE_ENV_KEYS.server);
  const admin = map.get(RUNTIME_IMAGE_ENV_KEYS.adminTools);
  if (!server || !admin) {
    throw new Error("runtime images env missing required keys");
  }
  return { serverImageRef: server, adminToolsImage: admin };
}
