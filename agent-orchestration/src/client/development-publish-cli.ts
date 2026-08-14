/**
 * Argv parser for development:publish (TA018).
 * Exact allowlist; rejects destination/credential/mode overrides.
 */

const ALLOWED_FLAGS = new Set(["--source-workflow-id"]);

export const DEVELOPMENT_PUBLISH_CLI_BANNED_FLAGS = [
  "--revision",
  "--sha",
  "--commit",
  "--local-ref",
  "--remote-ref",
  "--remote-url",
  "--remote",
  "--github-owner",
  "--github-repository",
  "--github-repo",
  "--github-base",
  "--github-head",
  "--pr-title",
  "--pr-body",
  "--token",
  "--ssh-key",
  "--known-hosts",
  "--publication-mode",
] as const;

export function parseDevelopmentPublishCliArgv(argv: string[]): {
  sourceDevelopmentRunWorkflowId: string;
} {
  for (const flag of DEVELOPMENT_PUBLISH_CLI_BANNED_FLAGS) {
    if (argv.includes(flag)) {
      throw new Error(
        `development:publish rejects operator override flag ${flag}`,
      );
    }
  }

  if (argv.length === 0) {
    throw new Error(
      "usage: development:publish -- --source-workflow-id <DevelopmentRunWorkflowId>",
    );
  }

  let sourceDevelopmentRunWorkflowId: string | undefined;
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i]!;
    if (!token.startsWith("--")) {
      throw new Error(
        "development:publish accepts only exact --flag VALUE pairs",
      );
    }
    if (!ALLOWED_FLAGS.has(token)) {
      throw new Error(
        `development:publish rejects unknown flag ${token}`,
      );
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`development:publish requires a value for ${token}`);
    }
    i += 1;
    if (token === "--source-workflow-id") {
      if (sourceDevelopmentRunWorkflowId !== undefined) {
        throw new Error("development:publish duplicate --source-workflow-id");
      }
      sourceDevelopmentRunWorkflowId = value;
    }
  }

  if (
    sourceDevelopmentRunWorkflowId === undefined ||
    sourceDevelopmentRunWorkflowId.length === 0
  ) {
    throw new Error(
      "usage: development:publish -- --source-workflow-id <DevelopmentRunWorkflowId>",
    );
  }

  return { sourceDevelopmentRunWorkflowId };
}
