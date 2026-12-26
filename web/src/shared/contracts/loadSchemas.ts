/**
 * AJV 2020 instances over the committed generated TypeSpec JSON Schema trees.
 * Registration and options live in `schemaRegistration.ts`, which the
 * build-time `contract-validators-plugin.ts` shares.
 * Normative publication policy: artifacts/rollout/schema-validator-gate.md
 * (Consumer conformance). Independent of the Rust probe and lewo_tests store;
 * alignment is enforced by schema_registration contract tests.
 */
import type Ajv2020 from "ajv/dist/2020.js";
import {
  collectSchemaRegistrations as collectRegistrations,
  contractAjvOptions,
  createRegisteredAjv,
  registerGeneratedSchemas as registerSchemas,
  toLocalUri,
  vocabularyContractAjvOptions,
  type LoadedSchema,
  type SchemaRegistration,
} from "./schemaRegistration";

/** Eager Vite JSON imports of the committed generated schema tree (browser-safe). */
const generatedSchemaModules = import.meta.glob(
  "../../../../contracts/onboarding/generated/json-schema/*.json",
  { eager: true, import: "default" },
) as Record<string, LoadedSchema>;

/**
 * Generated 018 vocabulary schema tree. It shares `$id` values such as
 * `CorrelationId.json` with the 001 tree, so it is registered in its own AJV
 * instance (`createVocabularyContractAjv`), never merged.
 */
const vocabularySchemaModules = import.meta.glob(
  "../../../../contracts/vocabulary/generated/json-schema/*.json",
  { eager: true, import: "default" },
) as Record<string, LoadedSchema>;

export type { SchemaRegistration };

/** Registration entries of a schema tree (default: the 001 tree). */
export function collectSchemaRegistrations(
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): SchemaRegistration[] {
  return collectRegistrations(modules);
}

/** Register a schema tree (default: the 001 tree) into an AJV instance. */
export function registerGeneratedSchemas(
  ajv: Ajv2020,
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): void {
  registerSchemas(ajv, modules);
}

/** Draft 2020-12 AJV instance with the full generated schema store pre-registered. */
export function createContractAjv(
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): Ajv2020 {
  return createRegisteredAjv(modules, contractAjvOptions);
}

/** Draft 2020-12 AJV instance for the 018 vocabulary schema tree. */
export function createVocabularyContractAjv(
  modules: Record<string, LoadedSchema> = vocabularySchemaModules,
): Ajv2020 {
  return createRegisteredAjv(modules, vocabularyContractAjvOptions);
}

export { generatedSchemaModules, toLocalUri, vocabularySchemaModules };
