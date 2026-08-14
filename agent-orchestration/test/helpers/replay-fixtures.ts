import fs from "node:fs";
import path from "node:path";
import { replayFixturesDir } from "./package-paths.js";

/**
 * Minimum TA005 committed Event History population that `test:replay` must
 * discover. Discovery is fail-closed over the filesystem: every
 * `*.history.json` under the fixtures dir is replayed, including any file
 * beyond this minimum set.
 */
export const REQUIRED_TA005_REPLAY_FIXTURES: readonly string[] = [
  "run-task-cancel-scope-a.history.json",
  "run-task-cancel-scope-b.history.json",
] as const;

/** Minimum TA011 full-pipeline history that must remain replayable. */
export const REQUIRED_TA011_REPLAY_FIXTURES: readonly string[] = [
  "run-task-ta011-happy.history.json",
] as const;

/** Minimum TA012 CommitTaskWorkflow history that must remain replayable. */
export const REQUIRED_TA012_REPLAY_FIXTURES: readonly string[] = [
  "commit-task-ta012-happy.history.json",
] as const;

/** Minimum TA016 DevelopmentRunWorkflow history that must remain replayable. */
export const REQUIRED_TA016_REPLAY_FIXTURES: readonly string[] = [
  "development-run-ta016-ready.history.json",
] as const;

/** Minimum TA017 Continue-As-New DevelopmentRunWorkflow histories (source + continuation). */
export const REQUIRED_TA017_REPLAY_FIXTURES: readonly string[] = [
  "development-run-ta017-can-source.history.json",
  "development-run-ta017-can-continuation.history.json",
] as const;

/** Minimum TA018 RemotePublicationWorkflow history that must remain replayable. */
export const REQUIRED_TA018_REPLAY_FIXTURES: readonly string[] = [
  "remote-publication-ta018-happy.history.json",
] as const;

const HISTORY_SUFFIX = ".history.json";

/**
 * Enumerate committed replay histories from the filesystem (sorted).
 * Does not consult a hard-coded replay allowlist for which files to include.
 */
export function listCommittedReplayHistoryFilenames(
  fixturesDir: string = replayFixturesDir(),
): string[] {
  if (!fs.existsSync(fixturesDir)) {
    throw new Error(`missing replay fixtures dir: ${fixturesDir}`);
  }
  const names = fs
    .readdirSync(fixturesDir)
    .filter((name) => name.endsWith(HISTORY_SUFFIX));
  names.sort((a, b) => a.localeCompare(b));
  return names;
}

export function assertRequiredReplayFixturesPresent(
  discovered: readonly string[],
): void {
  const set = new Set(discovered);
  for (const required of [
    ...REQUIRED_TA005_REPLAY_FIXTURES,
    ...REQUIRED_TA011_REPLAY_FIXTURES,
    ...REQUIRED_TA012_REPLAY_FIXTURES,
    ...REQUIRED_TA016_REPLAY_FIXTURES,
    ...REQUIRED_TA017_REPLAY_FIXTURES,
    ...REQUIRED_TA018_REPLAY_FIXTURES,
  ]) {
    if (!set.has(required)) {
      throw new Error(
        `replay gate missing required fixture: ${required} (discovered=${discovered.join(",")})`,
      );
    }
  }
}

export function resolveReplayFixturePath(
  filename: string,
  fixturesDir: string = replayFixturesDir(),
): string {
  return path.join(fixturesDir, filename);
}
