/**
 * First-party Vite plugin that offers `virtual:contract-validators`: one ready
 * check per schema of `src/shared/contracts/schemaIds.ts`, written at build
 * time by `ajv/dist/standalone`, so the browser never compiles code (FR-006).
 *
 * Registration and AJV options come from `schemaRegistration.ts`, which
 * `loadSchemas.ts` shares; the checks therefore match `createContractAjv` and
 * `createVocabularyContractAjv`. ajv writes its runtime helpers as `require`
 * calls; they are rewritten into ES imports.
 */
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import standaloneCode from "ajv/dist/standalone/index.js";
import type { Plugin } from "vite";
import {
  contractSchemaIds,
  vocabularyContractSchemaIds,
} from "./src/shared/contracts/schemaIds";
import {
  contractAjvOptions,
  createRegisteredAjv,
  vocabularyContractAjvOptions,
  type LoadedSchema,
} from "./src/shared/contracts/schemaRegistration";

export const CONTRACT_VALIDATORS_MODULE_ID = "virtual:contract-validators";

const ONBOARDING_MODULE_ID = `${CONTRACT_VALIDATORS_MODULE_ID}/onboarding`;
const VOCABULARY_MODULE_ID = `${CONTRACT_VALIDATORS_MODULE_ID}/vocabulary`;

export type ContractValidatorsTree = "onboarding" | "vocabulary";

const TREES = {
  onboarding: { ids: contractSchemaIds, options: contractAjvOptions },
  vocabulary: { ids: vocabularyContractSchemaIds, options: vocabularyContractAjvOptions },
} as const;

function webRoot(): string {
  const meta = import.meta.url;
  return meta.startsWith("file:") ? dirname(fileURLToPath(meta)) : process.cwd();
}

function readSchemaTree(tree: ContractValidatorsTree): Record<string, LoadedSchema> {
  const directory = join(webRoot(), "..", "contracts", tree, "generated", "json-schema");
  const modules: Record<string, LoadedSchema> = {};
  for (const fileName of readdirSync(directory).filter((name) => name.endsWith(".json")).sort()) {
    const path = join(directory, fileName);
    modules[path] = JSON.parse(readFileSync(path, "utf8")) as LoadedSchema;
  }
  return modules;
}

/** `module.exports` of a namespace import under both Node and bundler CommonJS interop. */
const COMMONJS_INTEROP =
  "const __commonjs = (ns) => (ns.default && ns.default.__esModule ? ns.default : ns);";

/** Replace every `require("…")` of the generated code by an ES namespace import. */
function importRuntimeHelpers(code: string): string {
  const locals = new Map<string, string>();
  const body = code
    .replace(/^"use strict";/, "")
    .replace(/require\("([^"]+)"\)/g, (_match, specifier: string) => {
      let local = locals.get(specifier);
      if (local === undefined) {
        local = `__runtime${locals.size}`;
        locals.set(specifier, local);
      }
      return `__commonjs(${local})`;
    });
  const imports = [...locals].map(([specifier, local]) => {
    const file = specifier.endsWith(".js") ? specifier : `${specifier}.js`;
    return `import * as ${local} from ${JSON.stringify(file)};`;
  });
  return [...imports, COMMONJS_INTEROP, body].join("\n");
}

/** ES module source with one exported ready check per schema id key of the tree. */
export function contractValidatorsModuleCode(tree: ContractValidatorsTree): string {
  const { ids, options } = TREES[tree];
  const ajv = createRegisteredAjv(readSchemaTree(tree), {
    ...options,
    code: { source: true, esm: true },
  });
  return importRuntimeHelpers(standaloneCode(ajv, { ...ids }));
}

const INDEX_CODE = [
  `export * as contractValidators from ${JSON.stringify(ONBOARDING_MODULE_ID)};`,
  `export * as vocabularyContractValidators from ${JSON.stringify(VOCABULARY_MODULE_ID)};`,
].join("\n");

export function contractValidatorsPlugin(): Plugin {
  const resolved = (id: string): string => `\0${id}`;
  return {
    name: "contract-validators",
    resolveId(id) {
      if (
        id === CONTRACT_VALIDATORS_MODULE_ID ||
        id === ONBOARDING_MODULE_ID ||
        id === VOCABULARY_MODULE_ID
      ) {
        return resolved(id);
      }
      return null;
    },
    load(id) {
      if (id === resolved(CONTRACT_VALIDATORS_MODULE_ID)) {
        return INDEX_CODE;
      }
      if (id === resolved(ONBOARDING_MODULE_ID)) {
        return contractValidatorsModuleCode("onboarding");
      }
      if (id === resolved(VOCABULARY_MODULE_ID)) {
        return contractValidatorsModuleCode("vocabulary");
      }
      return null;
    },
  };
}
