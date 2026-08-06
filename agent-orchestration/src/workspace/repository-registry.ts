import { failBoundary } from "../storage/errors.js";

/**
 * Trusted repositoryKey → absolute repository root resolver.
 * Caller-controlled repositoryKey selects a configured entry; it is never
 * concatenated into a filesystem path.
 */
export class ConfigRepositoryRegistry {
  readonly configuredRepositoryKey: string;
  readonly configuredRepositoryRoot: string;

  constructor(config: { repositoryKey: string; repositoryRoot: string }) {
    this.configuredRepositoryKey = config.repositoryKey;
    this.configuredRepositoryRoot = config.repositoryRoot;
  }

  resolve(repositoryKey: string): string {
    if (repositoryKey !== this.configuredRepositoryKey) {
      failBoundary(
        "orchestration_invariant_failed",
        "unknown or mismatched repositoryKey",
      );
    }
    return this.configuredRepositoryRoot;
  }
}
