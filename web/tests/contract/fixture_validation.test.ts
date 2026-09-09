import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { contractSchemaIds } from "@/shared/contracts/schemaIds";
import { createContractAjv } from "@/shared/contracts/loadSchemas";
import {
  parseAccountAccessUnavailable,
  parseApiError,
  parseLanguageProfileView,
  parseOnboardingEvent,
  parseOnboardingEventIngestionResult,
  parseProfileMutationRequest,
  parseProfileMutationResult,
  parseScreenDocument,
} from "@/shared/contracts/validate";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);
const MANIFEST_PATH = join(FIXTURES_ROOT, "manifest.json");

type FixtureEntry = {
  path: string;
  rootSchema: string;
  expected: "valid" | "invalid";
  rejectionLayer: "schema" | "application" | null;
  errorOrInvariantId: string | null;
  rationale: string;
};

type FixtureManifest = {
  version: number;
  fixtures: FixtureEntry[];
};

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function validateByRootSchema(
  rootSchema: string,
  value: unknown,
  sharedAjv?: ReturnType<typeof createContractAjv>,
) {
  switch (rootSchema) {
    case contractSchemaIds.accountAccessUnavailableError:
    case "AccountAccessUnavailableError.json":
      return parseAccountAccessUnavailable(value);
    case contractSchemaIds.apiError:
    case "v1/api-error.schema.json":
      return parseApiError(value);
    case contractSchemaIds.onboardingEvent:
    case "v1/onboarding-event.schema.json":
      return parseOnboardingEvent(value);
    case contractSchemaIds.onboardingEventIngestionResult:
    case "v1/onboarding-event-ingestion-result.schema.json":
      return parseOnboardingEventIngestionResult(value);
    case contractSchemaIds.screenDocument:
    case "v1/screen-document.schema.json":
      return parseScreenDocument(value);
    case contractSchemaIds.languageProfileView:
    case "v1/language-profile-view.schema.json":
      return parseLanguageProfileView(value);
    case contractSchemaIds.profileMutationRequest:
    case "v1/profile-mutation-request.schema.json":
      return parseProfileMutationRequest(value);
    case contractSchemaIds.profileMutationResult:
    case "v1/profile-mutation-result.schema.json":
      return parseProfileMutationResult(value);
    default: {
      const ajv = sharedAjv ?? createContractAjv();
      const validate = ajv.getSchema(rootSchema);
      if (!validate) {
        throw new Error(`Missing registered schema: ${rootSchema}`);
      }
      const ok = validate(value);
      if (!ok) {
        return {
          ok: false as const,
          issues: (validate.errors ?? []).map((error) => ({
            path: error.instancePath || "/",
            message: error.message ?? "Invalid value",
            keyword: error.keyword,
          })),
        };
      }
      return { ok: true as const, value };
    }
  }
}

describe("contract fixture validation", () => {
  const manifest = JSON.parse(readFileSync(MANIFEST_PATH, "utf8")) as FixtureManifest;
  const sharedManifestAjv = createContractAjv();

  it("loads manifest v1", () => {
    expect(manifest.version).toBe(1);
    expect(manifest.fixtures.length).toBeGreaterThan(0);
  });

  for (const entry of manifest.fixtures) {
    it(`${entry.expected}/${entry.rejectionLayer ?? "none"} ${entry.path}`, () => {
      const value = readFixture(entry.path);
      const result = validateByRootSchema(
        entry.rootSchema,
        value,
        sharedManifestAjv,
      );

      if (entry.expected === "valid") {
        expect(result.ok, JSON.stringify(result)).toBe(true);
        return;
      }

      if (entry.rejectionLayer === "schema") {
        expect(result.ok, entry.rationale).toBe(false);
        return;
      }

      // Application-negative: schema must accept; product rejection is later-phase.
      expect(result.ok, entry.rationale).toBe(true);
      expect(entry.errorOrInvariantId?.trim().length).toBeGreaterThan(0);
      expect(entry.rationale.trim().length).toBeGreaterThan(0);
    });
  }

  it("parseAccountAccessUnavailable accepts the AAU leaf", () => {
    const value = readFixture("errors/account-access-unavailable.json");
    const parsed = parseAccountAccessUnavailable(value);
    expect(parsed.ok).toBe(true);
  });

  it("parseAccountAccessUnavailable rejects other valid ApiError variants", () => {
    const otherError = {
      code: "native_language_required",
      messageId: "error.native_language_required",
      correlationId: "00000000-0000-4000-8000-000000000001",
    };
    expect(parseApiError(otherError).ok).toBe(true);
    const parsed = parseAccountAccessUnavailable(otherError);
    expect(parsed.ok).toBe(false);
  });

  it("rejects unknown onboarding event discriminators", () => {
    const value = readFixture("events/schema-negative/unknown-event-type.json");
    expect(parseOnboardingEvent(value).ok).toBe(false);
  });

  it("accepts skippable unknown extension envelopes via ScreenDocument", () => {
    const value = readFixture("screen-document/optional-extension-skippable.json");
    expect(parseScreenDocument(value).ok).toBe(true);
  });
});
