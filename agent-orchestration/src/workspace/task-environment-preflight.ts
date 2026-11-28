import { execFile } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { ApplicationFailure } from "@temporalio/common";
import { QUICKSTART_RUN_COMMAND } from "../validation/gates.js";

const exec = promisify(execFile);
const DOCKER_COMMANDS = new Set([
  QUICKSTART_RUN_COMMAND,
  "docker compose build app",
  "bash deploy/scripts/record-image-digest.sh",
  "bash deploy/scripts/smoke-local.sh --up",
]);

function failPreflight(message: string): never {
  throw ApplicationFailure.nonRetryable(message, "task_environment_unavailable");
}

/** A frozen task can declare specific registry releases it intends to install. */
export function cargoCandidatesForTask(instruction: string): readonly string[] {
  if (!instruction.includes("(cargo-prefetch:")) return [];
  const matches = [...instruction.matchAll(/\(cargo-prefetch:\s*([^)]*)\)/g)];
  const candidates = matches[0]?.[1]?.trim().split(/\s+/) ?? [];
  if (
    matches.length !== 1 ||
    candidates.length === 0 ||
    candidates.length > 16 ||
    candidates.some((candidate) => !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}@[0-9]+\.[0-9]+\.[0-9]+$/.test(candidate))
  ) {
    failPreflight("expected one cargo-prefetch declaration with exact crate@version entries");
  }
  return [...new Set(candidates)];
}

export async function preflightTaskEnvironment(input: {
  repositoryRoot: string;
  instruction: string;
  taskNamedCommands: readonly string[];
  cancellationSignal: AbortSignal;
}): Promise<void> {
  const candidates = cargoCandidatesForTask(input.instruction);
  const commands = input.taskNamedCommands;
  const needsDocker = commands.some((command) => DOCKER_COMMANDS.has(command));
  const needsCargo = candidates.length > 0 || commands.some((command) =>
    /^cargo (?:check|clippy|test) /.test(command) || command === QUICKSTART_RUN_COMMAND,
  );
  if (needsDocker) {
    try {
      await exec("docker", ["info", "--format", "{{.ServerVersion}}"], {
        cwd: input.repositoryRoot,
        signal: input.cancellationSignal,
        timeout: 15_000,
      });
    } catch {
      input.cancellationSignal.throwIfAborted();
      failPreflight("Docker daemon is unavailable to the trusted worker");
    }
  }
  if (!needsCargo) return;

  async function cargo(args: string[], cwd: string): Promise<void> {
    await exec("cargo", args, { cwd, signal: input.cancellationSignal, timeout: 90_000 });
  }

  async function fetchLocked(manifest: string, cwd: string): Promise<void> {
    const args = ["fetch", "--locked", "--manifest-path", manifest];
    try {
      await cargo([...args, "--offline"], cwd);
    } catch {
      input.cancellationSignal.throwIfAborted();
      await cargo(args, cwd);
      await cargo([...args, "--offline"], cwd);
    }
  }

  try {
    await fetchLocked("backend/Cargo.toml", input.repositoryRoot);
  } catch {
    input.cancellationSignal.throwIfAborted();
    failPreflight("Cargo workspace lockfile could not be fetched and verified offline");
  }
  if (candidates.length === 0) return;

  // Cargo resolves exact candidate releases in a clean manifest. This warms
  // the registry cache without changing the repository manifest or lockfile.
  const directory = await mkdtemp(join(tmpdir(), "lewo-cargo-preflight-"));
  try {
    await writeFile(join(directory, "Cargo.toml"), [
      '[package]',
      'name = "lewo-cargo-preflight"',
      'version = "0.0.0"',
      'edition = "2024"',
      'autobins = false',
      '[lib]',
      'path = "lib.rs"',
      '[dependencies]',
      ...candidates.map((candidate, index) => {
        const [name, version] = candidate.split("@");
        return `candidate_${index} = { package = "${name}", version = "=${version}" }`;
      }),
      "",
    ].join("\n"));
    await writeFile(join(directory, "lib.rs"), "");
    const resolve = ["generate-lockfile", "--manifest-path", "Cargo.toml"];
    try {
      await cargo([...resolve, "--offline"], directory);
    } catch {
      input.cancellationSignal.throwIfAborted();
      await cargo(resolve, directory);
    }
    await fetchLocked("Cargo.toml", directory);
    await cargo([...resolve, "--offline"], directory);
  } catch {
    input.cancellationSignal.throwIfAborted();
    failPreflight(`Cargo candidates could not be resolved and fetched offline (${candidates.join(", ")})`);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}
