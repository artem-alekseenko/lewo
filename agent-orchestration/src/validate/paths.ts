import fs from "node:fs";
import path from "node:path";

/**
 * Locate `agent-orchestration/` whether running from `dist/validate` or
 * `dist-test/src/validate`.
 */
export function agentOrchestrationPackageRoot(): string {
  let current = __dirname;
  for (let i = 0; i < 8; i += 1) {
    const candidate = path.join(current, "package.json");
    if (fs.existsSync(candidate)) {
      try {
        const parsed = JSON.parse(fs.readFileSync(candidate, "utf8")) as {
          name?: string;
        };
        if (parsed.name === "@lewo/agent-orchestration") {
          return current;
        }
      } catch {
        // continue walking
      }
    }
    const parent = path.dirname(current);
    if (parent === current) {
      break;
    }
    current = parent;
  }
  throw new Error(
    "unable to locate @lewo/agent-orchestration package root from validate/paths",
  );
}

/** Generic fail-closed authority path error (no filesystem detail leakage). */
export class AuthorityPathError extends Error {
  override readonly name = "AuthorityPathError";

  constructor(message = "authority file unavailable") {
    super(message);
  }
}

let repositoryRootOverrideForTests: string | undefined;

/** Test-only: override repository root used for `.agent` authority resolution. */
export function setRepositoryRootForTests(root: string | undefined): void {
  repositoryRootOverrideForTests = root;
}

/**
 * Repository root containing `.agent/`, resolved with realpath.
 */
export function repositoryRoot(): string {
  const raw =
    repositoryRootOverrideForTests !== undefined
      ? repositoryRootOverrideForTests
      : path.resolve(agentOrchestrationPackageRoot(), "..");
  try {
    return fs.realpathSync(raw);
  } catch {
    throw new AuthorityPathError("repository root unavailable");
  }
}

function isInsideRoot(targetReal: string, rootReal: string): boolean {
  const rootPrefix = rootReal.endsWith(path.sep)
    ? rootReal
    : `${rootReal}${path.sep}`;
  return targetReal === rootReal || targetReal.startsWith(rootPrefix);
}

/**
 * Resolve an authority file under the committed `.agent` package.
 *
 * Fail-closed:
 * 1. realpath repository root
 * 2. realpath target
 * 3. require target inside repository root and `.agent` authority root
 * 4. require a readable regular file
 *
 * Does not leak arbitrary filesystem error contents.
 */
export function resolveAuthorityFile(repoRelativePath: string): string {
  if (
    typeof repoRelativePath !== "string" ||
    repoRelativePath.length === 0 ||
    path.isAbsolute(repoRelativePath)
  ) {
    throw new AuthorityPathError("authority file unavailable");
  }
  const normalized = path.normalize(repoRelativePath);
  if (
    normalized === ".." ||
    normalized.startsWith(`..${path.sep}`) ||
    normalized.includes(`${path.sep}..${path.sep}`) ||
    normalized.endsWith(`${path.sep}..`)
  ) {
    throw new AuthorityPathError("authority file unavailable");
  }

  const repoRoot = repositoryRoot();
  let agentRoot: string;
  try {
    agentRoot = fs.realpathSync(path.join(repoRoot, ".agent"));
  } catch {
    throw new AuthorityPathError("authority file unavailable");
  }

  const joined = path.resolve(repoRoot, normalized);
  let targetReal: string;
  try {
    targetReal = fs.realpathSync(joined);
  } catch {
    throw new AuthorityPathError("authority file unavailable");
  }

  if (!isInsideRoot(targetReal, repoRoot) || !isInsideRoot(targetReal, agentRoot)) {
    throw new AuthorityPathError("authority file escapes authority root");
  }

  let stat: fs.Stats;
  try {
    stat = fs.statSync(targetReal);
  } catch {
    throw new AuthorityPathError("authority file unavailable");
  }
  if (!stat.isFile()) {
    throw new AuthorityPathError("authority file unavailable");
  }
  try {
    fs.accessSync(targetReal, fs.constants.R_OK);
  } catch {
    throw new AuthorityPathError("authority file unavailable");
  }
  return targetReal;
}

export function agentSchemaPath(
  name: "implementation-report.schema.json" | "review-result.schema.json",
): string {
  return resolveAuthorityFile(path.join(".agent", "schemas", name));
}

export function readJsonFile(filePath: string): unknown {
  const text = fs.readFileSync(filePath, "utf8");
  return JSON.parse(text) as unknown;
}
