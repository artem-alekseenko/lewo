import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import playwrightConfig from "../../playwright.config";
import {
  GUIDED_API_PROXY_TARGET,
  VITE_PLAYWRIGHT_HOST,
  VITE_PLAYWRIGHT_ORIGIN,
  VITE_PLAYWRIGHT_PORT,
  vitePlaywrightHttpSettings,
} from "../../vite-playwright-origin";

const webRoot = join(dirname(fileURLToPath(import.meta.url)), "../..");

describe("Vite/Playwright origin wiring", () => {
  it("uses one loopback origin for Vite server, preview, and Playwright baseURL", () => {
    expect(VITE_PLAYWRIGHT_ORIGIN).toBe("http://127.0.0.1:5173");
    expect(vitePlaywrightHttpSettings).toEqual({
      host: VITE_PLAYWRIGHT_HOST,
      port: VITE_PLAYWRIGHT_PORT,
      strictPort: true,
      proxy: {
        "/api": {
          target: GUIDED_API_PROXY_TARGET,
          changeOrigin: false,
        },
      },
    });

    expect(playwrightConfig.use?.baseURL).toBe(VITE_PLAYWRIGHT_ORIGIN);
    expect(playwrightConfig.webServer).toEqual(
      expect.objectContaining({
        command: "npm run dev",
        url: VITE_PLAYWRIGHT_ORIGIN,
      }),
    );

    const viteSource = readFileSync(join(webRoot, "vite.config.ts"), "utf8");
    expect(viteSource).toContain("vitePlaywrightHttpSettings");
    expect(viteSource).toMatch(/server:\s*vitePlaywrightHttpSettings/);
    expect(viteSource).toMatch(/preview:\s*vitePlaywrightHttpSettings/);
  });

  it("proxies /api to the guided backend default listener so Playwright stays same-origin", () => {
    expect(GUIDED_API_PROXY_TARGET).toBe("http://127.0.0.1:8080");
    expect(vitePlaywrightHttpSettings.proxy["/api"].target).toBe(
      GUIDED_API_PROXY_TARGET,
    );
  });

  it("collects Playwright specs under tests/e2e without overlapping Vitest includes", () => {
    expect(playwrightConfig.testDir).toBe("./tests/e2e");
    expect(playwrightConfig.testMatch).toBe("**/*.spec.ts");

    const viteSource = readFileSync(join(webRoot, "vite.config.ts"), "utf8");
    expect(viteSource).toContain('include: ["tests/**/*.test.ts"]');
  });
});
