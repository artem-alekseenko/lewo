/**
 * Minimal non-model child environment for deterministic validation gates.
 * MUST NOT forward model/provider credentials or ambient execution controls
 * that can change what deterministic gates execute (NODE_OPTIONS, npm userconfig).
 */

const ALLOWLIST = [
  "PATH",
  "HOME",
  "LANG",
  "LC_ALL",
  "LC_CTYPE",
  "TMPDIR",
  "TMP",
  "TEMP",
  "USER",
  "LOGNAME",
  "TERM",
  "npm_config_cache",
  "NPM_CONFIG_CACHE",
] as const;

/** Ambient controls that must never be inherited into validation children. */
const FORBIDDEN_AMBIENT_CONTROLS = [
  "NODE_OPTIONS",
  "NODE_PATH",
  "npm_config_userconfig",
  "NPM_CONFIG_USERCONFIG",
  "npm_config_globalconfig",
  "NPM_CONFIG_GLOBALCONFIG",
] as const;

const BANNED_CREDENTIAL_KEYS = [
  "OPENAI_API_KEY",
  "CODEX_API_KEY",
  "CURSOR_API_KEY",
  "ANTHROPIC_API_KEY",
  "AWS_SECRET_ACCESS_KEY",
  "AWS_ACCESS_KEY_ID",
  "GITHUB_TOKEN",
  "GH_TOKEN",
] as const;

export function buildValidationChildEnvironment(
  parentEnv: NodeJS.ProcessEnv,
): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    CI: "1",
    GIT_TERMINAL_PROMPT: "0",
  };
  for (const key of ALLOWLIST) {
    const value = parentEnv[key];
    if (typeof value === "string" && value.length > 0) {
      env[key] = value;
    }
  }
  for (const banned of BANNED_CREDENTIAL_KEYS) {
    delete env[banned];
  }
  for (const banned of FORBIDDEN_AMBIENT_CONTROLS) {
    delete env[banned];
  }
  return env;
}

/** Exact credential values present in parent env (for redaction; never persisted). */
export function collectValidationCredentialSecrets(
  parentEnv: NodeJS.ProcessEnv,
): readonly string[] {
  const secrets: string[] = [];
  for (const key of BANNED_CREDENTIAL_KEYS) {
    const value = parentEnv[key];
    if (typeof value === "string" && value.length > 0) {
      secrets.push(value);
    }
  }
  return secrets;
}
