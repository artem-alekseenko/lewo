import { devices } from "@playwright/test";
import { describe, expect, it } from "vitest";
import playwrightConfig, {
  PLAYWRIGHT_BROWSER_EVIDENCE_ROLE,
} from "../../playwright.config";

describe("Playwright supporting automation projects", () => {
  it("registers Chromium, Firefox, and WebKit as supporting automation only", () => {
    expect(PLAYWRIGHT_BROWSER_EVIDENCE_ROLE).toBe("supporting-automation-only");

    const projects = playwrightConfig.projects ?? [];
    expect(projects.map((project) => project.name)).toEqual([
      "chromium",
      "firefox",
      "webkit",
    ]);

    const expectedDevices = [
      devices["Desktop Chrome"],
      devices["Desktop Firefox"],
      devices["Desktop Safari"],
    ];

    for (const [index, project] of projects.entries()) {
      expect(project.metadata).toEqual({
        evidenceRole: PLAYWRIGHT_BROWSER_EVIDENCE_ROLE,
      });
      expect(project.use).toEqual(expect.objectContaining(expectedDevices[index]));
      expect(project.use?.channel).toBeUndefined();
    }
  });

  it("does not register real Chrome, Edge, or Safari channels as release evidence", () => {
    const names = (playwrightConfig.projects ?? []).map((project) => project.name);
    expect(names).not.toEqual(expect.arrayContaining(["chrome", "msedge", "safari"]));
    expect(names.filter((name) => /edge|safari/i.test(name ?? ""))).toEqual([]);
  });

  it("serializes supporting projects because guided_server binds 127.0.0.1:8080 exclusively", () => {
    expect(playwrightConfig.workers).toBe(1);
  });

  it("blocks service workers so Playwright mutation abort routing is not bypassed", () => {
    expect(playwrightConfig.use?.serviceWorkers).toBe("block");
  });
});
