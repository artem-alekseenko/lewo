import { describe, expect, it } from "vitest";
import { classifyExtensionSection } from "@/shared/contracts/extensions";
import { parseOptionalExtensionSection, parseScreenDocument } from "@/shared/contracts/validate";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

describe("extension section classification", () => {
  const betaNotice = readFixture(
    "screen-document/unknown-skippable-extension-beta-notice.json",
  );

  it("classifies a supported extension as supported", () => {
    const result = classifyExtensionSection(betaNotice, [
      { componentType: "beta_notice", versions: [1], variants: ["default"] },
    ]);
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.value.kind).toBe("supported");
    }
  });

  it("classifies beta_notice as skipped unsupported when the client lacks its tuple", () => {
    const result = classifyExtensionSection(betaNotice, [
      { componentType: "tips_banner", versions: [1], variants: ["default"] },
    ]);
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.value).toEqual({
        kind: "skipped_unsupported",
        extensionId: "beta_notice",
        componentType: "beta_notice",
        extensionVersion: 1,
        variant: "default",
      });
    }
  });

  it("keeps known optional sections distinct from extensions", () => {
    const progress = readFixture("screen-document/known-optional-progress-indicator.json");
    expect(parseOptionalExtensionSection(progress).ok).toBe(false);
    const document = readFixture("screen-document/optional-extension-skippable.json");
    expect(parseScreenDocument(document).ok).toBe(true);
  });

  it("rejects malformed extension envelopes before classification", () => {
    const malformed = {
      extensionId: "broken",
      componentType: "beta_notice",
      extensionVersion: 1,
      variant: "default",
      // missing skippable/copy
    };
    const result = classifyExtensionSection(malformed, []);
    expect(result.ok).toBe(false);
  });
});
