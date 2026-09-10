/**
 * Guided Vue production-build recording (T224) with T231 entry wiring.
 *
 * `npm run build` is recorded in `web/package.json` as `vue-tsc --noEmit && vite build`
 * (quickstart §2, plan Delivery hashed Vue assets). The production entry registers
 * the first-party hashed-shell worker through `register_service_worker.ts` (T231);
 * Workbox / vite-plugin-pwa remain out of the toolchain. Full `npm run build`
 * success after this wiring is T232.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

type WebPackageJson = {
  scripts?: Record<string, string>;
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
};

const GUIDED_PRODUCTION_BUILD = "vue-tsc --noEmit && vite build";
const SERVICE_WORKER_PACKAGES = [
  "vite-plugin-pwa",
  "workbox-build",
  "workbox-window",
] as const;

function packageJson(): WebPackageJson {
  return JSON.parse(readFileSync("package.json", "utf8")) as WebPackageJson;
}

describe("guided Vue production build recording (T224)", () => {
  it("records npm run build as vue-tsc --noEmit && vite build", () => {
    expect(packageJson().scripts?.build).toBe(GUIDED_PRODUCTION_BUILD);
  });

  it("registers the first-party hashed-shell worker from the production entry without Workbox", () => {
    const pkg = packageJson();
    const main = readFileSync("src/main.ts", "utf8");
    const app = readFileSync("src/App.vue", "utf8");
    const vite = readFileSync("vite.config.ts", "utf8");

    expect(main).toMatch(/from "\.\/app\/register_service_worker"/);
    expect(main).toMatch(/registerServiceWorker\(/);
    expect(main).not.toMatch(/navigator\.serviceWorker/);
    expect(main).not.toMatch(/serviceWorker\.register/);
    expect(main).not.toMatch(/from\s+["'][^"']*service-worker/);
    expect(app).not.toMatch(/register_service_worker/);
    expect(app).not.toMatch(/navigator\.serviceWorker/);
    expect(vite).not.toMatch(/vite-plugin-pwa|workbox|injectManifest|registerType/);

    for (const name of SERVICE_WORKER_PACKAGES) {
      expect(pkg.dependencies ?? {}).not.toHaveProperty(name);
      expect(pkg.devDependencies ?? {}).not.toHaveProperty(name);
    }
  });
});
