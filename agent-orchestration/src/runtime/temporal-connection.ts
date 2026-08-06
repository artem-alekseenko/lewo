import fs from "node:fs";
import path from "node:path";
import type { TLSConfig } from "@temporalio/common/lib/internal-non-workflow";
import { failBoundary } from "../storage/errors.js";
import { loadRuntimeMode, type LewoRuntimeMode } from "./mode.js";

/** Development loopback defaults (TA003 local topology). */
export const DEFAULT_TEMPORAL_ADDRESS = "127.0.0.1:7233";
export const DEFAULT_TEMPORAL_NAMESPACE = "lewo-agent-dev";

/**
 * Temporal connectivity resolved for the current runtime mode (TA013.1).
 *
 * Production requires explicit address + namespace + mTLS material.
 * Development retains loopback defaults; TLS may be absent for local loopback.
 */
export interface TemporalConnectionConfig {
  mode: LewoRuntimeMode;
  address: string;
  namespace: string;
  /**
   * SDK TLS options. Present only when TLS files are configured.
   * Production always populates this (mTLS mandatory).
   */
  tls?: TLSConfig;
}

export interface NativeConnectionConnectOptions {
  address: string;
  tls?: TLSConfig;
}

export interface ClientConnectionConnectOptions {
  address: string;
  tls?: TLSConfig;
}

const TLS_CA_ENV = "TEMPORAL_TLS_CA_PATH";
const TLS_CERT_ENV = "TEMPORAL_TLS_CERT_PATH";
const TLS_KEY_ENV = "TEMPORAL_TLS_KEY_PATH";
const TLS_SERVER_NAME_ENV = "TEMPORAL_TLS_SERVER_NAME";

/** Exact private-key modes accepted after masking file-type bits. */
const PRIVATE_KEY_ALLOWED_MODES = new Set<number>([0o400, 0o600]);

function isLoopbackAddress(address: string): boolean {
  const host = address.includes("://")
    ? new URL(address).hostname
    : address.split(":")[0] ?? "";
  return host === "127.0.0.1" || host === "localhost" || host === "::1";
}

/**
 * Open a local TLS secret for read with O_NOFOLLOW where the platform
 * supports it (required on production Linux). Validates against the same
 * opened descriptor (fstat + read) to avoid an lstat→path-read replacement
 * window. Errors never include path or PEM bytes.
 */
function openTlsSecretFd(absPath: string, label: string): number {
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

/**
 * Load TLS material from Ansible-provisioned filesystem secret paths.
 * Never returns certificate/key bytes in errors; never logs paths as secrets.
 */
function loadTlsSecretFile(rawPath: string, label: string): Uint8Array {
  const trimmed = rawPath.trim();
  if (!trimmed || !path.isAbsolute(trimmed)) {
    failBoundary(
      "orchestration_invariant_failed",
      `${label} must be an absolute path`,
    );
  }

  // Reject canonical divergence from symlinked parents (or non-normalized paths).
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

  const fd = openTlsSecretFd(trimmed, label);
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
    if (label === TLS_KEY_ENV) {
      // Exact policy: 0400 or 0600 only (no <= 0600 numeric comparison).
      if (!PRIVATE_KEY_ALLOWED_MODES.has(mode)) {
        failBoundary(
          "orchestration_invariant_failed",
          `${label} has unsafe permissions`,
        );
      }
    } else if ((mode & 0o022) !== 0) {
      // CA / client certificate: reject group/world writable.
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
    return new Uint8Array(bytes);
  } finally {
    try {
      fs.closeSync(fd);
    } catch {
      // ignore
    }
  }
}

function loadProductionTls(env: NodeJS.ProcessEnv): TLSConfig {
  const caRaw = env[TLS_CA_ENV]?.trim();
  const certRaw = env[TLS_CERT_ENV]?.trim();
  const keyRaw = env[TLS_KEY_ENV]?.trim();

  if (!caRaw || !certRaw || !keyRaw) {
    failBoundary(
      "orchestration_invariant_failed",
      "production Temporal requires TEMPORAL_TLS_CA_PATH, TEMPORAL_TLS_CERT_PATH, and TEMPORAL_TLS_KEY_PATH",
    );
  }

  const serverRootCACertificate = loadTlsSecretFile(caRaw, TLS_CA_ENV);
  const crt = loadTlsSecretFile(certRaw, TLS_CERT_ENV);
  const key = loadTlsSecretFile(keyRaw, TLS_KEY_ENV);

  const serverName = env[TLS_SERVER_NAME_ENV]?.trim();
  const tls: TLSConfig = {
    serverRootCACertificate,
    clientCertPair: { crt, key },
  };
  if (serverName && serverName.length > 0) {
    tls.serverNameOverride = serverName;
  }
  return tls;
}

/**
 * Shared Temporal connection configuration for every Worker and operator client.
 *
 * Call sites MUST use {@link buildNativeConnectionConnectOptions} /
 * {@link buildClientConnectionConnectOptions} rather than constructing
 * security-sensitive options independently.
 */
export function loadTemporalConnectionConfig(
  env: NodeJS.ProcessEnv = process.env,
): TemporalConnectionConfig {
  const mode = loadRuntimeMode(env);

  if (mode === "production") {
    return loadProductionTemporalConnectionConfig(env);
  }
  return loadDevelopmentTemporalConnectionConfig(env);
}

function loadProductionTemporalConnectionConfig(
  env: NodeJS.ProcessEnv,
): TemporalConnectionConfig {
  const address = env.TEMPORAL_ADDRESS?.trim();
  const namespace = env.TEMPORAL_NAMESPACE?.trim();

  if (!address) {
    failBoundary(
      "orchestration_invariant_failed",
      "production mode requires explicit TEMPORAL_ADDRESS",
    );
  }
  if (!namespace) {
    failBoundary(
      "orchestration_invariant_failed",
      "production mode requires explicit TEMPORAL_NAMESPACE",
    );
  }
  if (namespace.length === 0 || !/^[A-Za-z0-9._-]+$/.test(namespace)) {
    failBoundary(
      "orchestration_invariant_failed",
      "TEMPORAL_NAMESPACE has invalid characters",
    );
  }

  // TEMPORAL_ALLOW_NON_LOOPBACK is intentionally ignored as production authority.
  const tls = loadProductionTls(env);

  return {
    mode: "production",
    address,
    namespace,
    tls,
  };
}

function loadDevelopmentTemporalConnectionConfig(
  env: NodeJS.ProcessEnv,
): TemporalConnectionConfig {
  const address = env.TEMPORAL_ADDRESS?.trim() || DEFAULT_TEMPORAL_ADDRESS;
  const namespace = env.TEMPORAL_NAMESPACE?.trim() || DEFAULT_TEMPORAL_NAMESPACE;

  if (address.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "TEMPORAL_ADDRESS must be non-empty when set",
    );
  }
  if (namespace.length === 0) {
    failBoundary(
      "orchestration_invariant_failed",
      "TEMPORAL_NAMESPACE must be non-empty when set",
    );
  }
  if (!/^[A-Za-z0-9._-]+$/.test(namespace)) {
    failBoundary(
      "orchestration_invariant_failed",
      "TEMPORAL_NAMESPACE has invalid characters",
    );
  }

  const allowNonLoopback = env.TEMPORAL_ALLOW_NON_LOOPBACK === "1";
  if (!isLoopbackAddress(address) && !allowNonLoopback) {
    failBoundary(
      "orchestration_invariant_failed",
      `TEMPORAL_ADDRESS must be loopback for local TA003/TA004 topology (got ${address}). Set TEMPORAL_ALLOW_NON_LOOPBACK=1 only for explicitly authorized non-local development use.`,
    );
  }

  const caRaw = env[TLS_CA_ENV]?.trim();
  const certRaw = env[TLS_CERT_ENV]?.trim();
  const keyRaw = env[TLS_KEY_ENV]?.trim();
  const anyTls = Boolean(caRaw || certRaw || keyRaw);

  if (anyTls) {
    if (!caRaw || !certRaw || !keyRaw) {
      failBoundary(
        "orchestration_invariant_failed",
        "development TLS requires TEMPORAL_TLS_CA_PATH, TEMPORAL_TLS_CERT_PATH, and TEMPORAL_TLS_KEY_PATH together",
      );
    }
    return {
      mode: "development",
      address,
      namespace,
      tls: loadProductionTls(env),
    };
  }

  return {
    mode: "development",
    address,
    namespace,
  };
}

/** Options for `@temporalio/worker` NativeConnection.connect. */
export function buildNativeConnectionConnectOptions(
  config: TemporalConnectionConfig,
): NativeConnectionConnectOptions {
  if (config.tls) {
    return { address: config.address, tls: config.tls };
  }
  return { address: config.address };
}

/** Options for `@temporalio/client` Connection.connect. */
export function buildClientConnectionConnectOptions(
  config: TemporalConnectionConfig,
): ClientConnectionConnectOptions {
  if (config.tls) {
    return { address: config.address, tls: config.tls };
  }
  return { address: config.address };
}
