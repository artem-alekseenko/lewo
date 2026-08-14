import fs from "node:fs";
import path from "node:path";
import { failBoundary } from "../storage/errors.js";

const PRIVATE_KEY_ALLOWED_MODES = new Set<number>([0o400, 0o600]);
const TOKEN_ALLOWED_MODES = new Set<number>([0o400, 0o600]);

function openSecretFd(absPath: string, label: string): number {
  const flags =
    fs.constants.O_RDONLY |
    (typeof fs.constants.O_NOFOLLOW === "number" ? fs.constants.O_NOFOLLOW : 0);
  try {
    return fs.openSync(absPath, flags);
  } catch (error) {
    const code =
      error !== null && typeof error === "object" && "code" in error
        ? String((error as { code: unknown }).code)
        : "";
    if (code === "ELOOP" || code === "EMLINK") {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} must not be a symbolic link`,
      );
    }
    if (code === "ENOENT") {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} must exist`,
      );
    }
    failBoundary(
      "orchestration_invariant_failed",
      `${label} unreadable`,
    );
  }
}

export type SecureSecretModePolicy = "private_key" | "token" | "known_hosts";

/**
 * Load a local secret file with O_NOFOLLOW + fstat permission checks.
 *
 * Runtime authority (aligned with Temporal TLS secret loading):
 * - absolute path
 * - parent realpath / no symlink traversal
 * - O_NOFOLLOW open
 * - regular file
 * - mode policy (private_key/token: 0400|0600; known_hosts: not group/world writable)
 * - non-empty content
 *
 * Ownership authority split:
 * - Runtime does **not** claim uid ownership checks (same as TLS secrets).
 * - Deployment/DAC provisions Unix-role ownership (e.g. `lewo-publisher` for
 *   `idempotency.publisher` in the capability matrix). Production publisher
 *   credential file ownership follows that deferred deployment model.
 *
 * Errors never include path or secret bytes.
 */
export function loadSecureSecretFile(
  rawPath: string,
  label: string,
  modePolicy: SecureSecretModePolicy,
): Buffer {
  const trimmed = rawPath.trim();
  if (!trimmed || !path.isAbsolute(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be an absolute path`,
    );
  }

  const parentAbs = path.dirname(trimmed);
  let parentReal: string;
  try {
    parentReal = fs.realpathSync(parentAbs);
  } catch {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must exist`,
    );
  }
  const canonicalLeaf = path.join(parentReal, path.basename(trimmed));
  if (canonicalLeaf !== trimmed) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} path must not traverse symbolic links`,
    );
  }

  const fd = openSecretFd(trimmed, label);
  try {
    let st: fs.Stats;
    try {
      st = fs.fstatSync(fd);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} unreadable`,
      );
    }
    if (st.isSymbolicLink()) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} must not be a symbolic link`,
      );
    }
    if (!st.isFile()) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} must be a regular file`,
      );
    }

    const mode = st.mode & 0o777;
    if (modePolicy === "private_key" || modePolicy === "token") {
      const allowed =
        modePolicy === "private_key"
          ? PRIVATE_KEY_ALLOWED_MODES
          : TOKEN_ALLOWED_MODES;
      if (!allowed.has(mode)) {
        failBoundary(
          "orchestration_invariant_failed",
          `${label} has unsafe permissions`,
        );
      }
    } else if ((mode & 0o022) !== 0) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} has unsafe permissions`,
      );
    }

    let bytes: Buffer;
    try {
      bytes = fs.readFileSync(fd);
    } catch {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} unreadable`,
      );
    }
    if (bytes.length === 0) {
      failBoundary(
        "orchestration_invariant_failed",
        `${label} must not be empty`,
      );
    }
    return bytes;
  } finally {
    try {
      fs.closeSync(fd);
    } catch {
      // ignore
    }
  }
}

/**
 * Validate a secret path exists with secure constraints without returning bytes.
 * Used during config load so paths are checked fail-closed before Activities run.
 */
export function assertSecureSecretFilePath(
  rawPath: string,
  label: string,
  modePolicy: SecureSecretModePolicy,
): string {
  loadSecureSecretFile(rawPath, label, modePolicy);
  return rawPath.trim();
}
