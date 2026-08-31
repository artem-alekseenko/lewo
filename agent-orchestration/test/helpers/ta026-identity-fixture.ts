/**
 * Isolated temporary package/repo layout for TA026 identity mutation tests.
 *
 * Never mutates the real repository checkout.
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { computeDevelopmentRuntimeIdentity } from "../../src/runtime/development-runtime-identity.js";

export interface Ta026IdentityFixture {
  readonly root: string;
  readonly repositoryRoot: string;
  readonly packageRoot: string;
  readonly backendDir: string;
  readonly specsDir: string;
  cleanup(): void;
}

/**
 * Minimal layout sufficient for computeDevelopmentRuntimeIdentity:
 *
 *   temp/
 *     repo/
 *       backend/
 *       specs/
 *       agent-orchestration/
 *         package.json
 *         package-lock.json
 *         tsconfig.json
 *         src/index.ts
 */
export function createTa026IdentityFixture(
  prefix = "ta026-identity-",
): Ta026IdentityFixture {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  const repositoryRoot = path.join(root, "repo");
  const packageRoot = path.join(repositoryRoot, "agent-orchestration");
  const backendDir = path.join(repositoryRoot, "backend");
  const specsDir = path.join(repositoryRoot, "specs");
  fs.mkdirSync(path.join(packageRoot, "src"), { recursive: true });
  fs.mkdirSync(backendDir, { recursive: true });
  fs.mkdirSync(specsDir, { recursive: true });
  fs.writeFileSync(
    path.join(packageRoot, "package.json"),
    '{"name":"ta026-fixture","version":"0.0.0","private":true}\n',
    "utf8",
  );
  fs.writeFileSync(
    path.join(packageRoot, "package-lock.json"),
    '{"name":"ta026-fixture","lockfileVersion":3,"packages":{}}\n',
    "utf8",
  );
  fs.writeFileSync(
    path.join(packageRoot, "tsconfig.json"),
    '{"compilerOptions":{"strict":true,"rootDir":"src","outDir":"dist"}}\n',
    "utf8",
  );
  fs.writeFileSync(
    path.join(packageRoot, "src", "index.ts"),
    "export const ta026Fixture = true;\n",
    "utf8",
  );

  return {
    root,
    repositoryRoot: fs.realpathSync(repositoryRoot),
    packageRoot: fs.realpathSync(packageRoot),
    backendDir,
    specsDir,
    cleanup() {
      fs.rmSync(root, { recursive: true, force: true });
    },
  };
}

export const TA026_FIXTURE_MODEL_RUNTIME_PROFILE_DIGEST =
  "model-runtime-profile/1:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

export function computeFixtureIdentity(
  fixture: Ta026IdentityFixture,
  nodeVersion = "26.5.0",
  modelRuntimeProfileDigest = TA026_FIXTURE_MODEL_RUNTIME_PROFILE_DIGEST,
) {
  return computeDevelopmentRuntimeIdentity({
    packageRoot: fixture.packageRoot,
    repositoryKey: "lewo",
    repositoryRoot: fixture.repositoryRoot,
    nodeVersion,
    modelRuntimeProfileDigest,
  });
}
