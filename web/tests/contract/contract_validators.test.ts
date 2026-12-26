/** FR-006: build-time ready checks give the verdict and issues of the AJV instances. */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  contractValidators,
  vocabularyContractValidators,
  type ContractReadyCheck,
} from "virtual:contract-validators";
import { contractValidatorsModuleCode } from "../../contract-validators-plugin";
import {
  createContractAjv,
  createVocabularyContractAjv,
} from "@/shared/contracts/loadSchemas";
import {
  contractSchemaIds,
  vocabularyContractSchemaIds,
} from "@/shared/contracts/schemaIds";
import { toIssues } from "@/shared/contracts/validate";

const CONTRACTS_ROOT = join(import.meta.dirname, "../../../contracts");

type Fixture = { path: string; rootSchema: string };

function readJson(path: string): unknown {
  return JSON.parse(readFileSync(path, "utf8"));
}

const trees = [
  {
    name: "onboarding",
    fixturesRoot: join(CONTRACTS_ROOT, "onboarding/fixtures/v1"),
    ids: contractSchemaIds as Record<string, string>,
    checks: contractValidators as Record<string, ContractReadyCheck>,
    ajv: createContractAjv(),
  },
  {
    name: "vocabulary",
    fixturesRoot: join(CONTRACTS_ROOT, "vocabulary/fixtures/v1"),
    ids: vocabularyContractSchemaIds as Record<string, string>,
    checks: vocabularyContractValidators as Record<string, ContractReadyCheck>,
    ajv: createVocabularyContractAjv(),
  },
] as const;

describe("virtual:contract-validators", () => {
  for (const tree of trees) {
    it(`offers one ready check per ${tree.name} schema id`, () => {
      expect(Object.keys(tree.checks).sort()).toEqual(Object.keys(tree.ids).sort());
      for (const check of Object.values(tree.checks)) {
        expect(typeof check).toBe("function");
      }
    });

    it(`matches the ${tree.name} ajv instance on every contract fixture`, () => {
      const keyById = new Map(Object.entries(tree.ids).map(([key, id]) => [id, key]));
      const manifest = readJson(join(tree.fixturesRoot, "manifest.json")) as {
        fixtures: Fixture[];
      };
      const fixtures = manifest.fixtures.filter((f) => keyById.has(f.rootSchema));
      expect(fixtures.length).toBeGreaterThan(0);

      let refused = 0;
      for (const fixture of fixtures) {
        const value = readJson(join(tree.fixturesRoot, fixture.path));
        const check = tree.checks[keyById.get(fixture.rootSchema)!]!;
        const compiled = tree.ajv.getSchema(fixture.rootSchema);
        expect(compiled, fixture.path).toBeDefined();

        const readyVerdict = check(value);
        const ajvVerdict = compiled!(value);
        expect(readyVerdict, fixture.path).toBe(ajvVerdict);
        if (!ajvVerdict) {
          refused += 1;
          expect(check.errors, fixture.path).toEqual(compiled!.errors);
          expect(toIssues(check.errors), fixture.path).toEqual(toIssues(compiled!.errors));
        }
      }
      if (tree.name === "onboarding") {
        expect(refused).toBeGreaterThan(0);
      }
    });

    it(`writes the ${tree.name} module with imports and without require`, () => {
      const code = contractValidatorsModuleCode(tree.name);
      expect(code).toMatch(/^import \* as __runtime0 from "ajv/m);
      expect(code).not.toMatch(/\brequire\s*\(/);
    });
  }
});
