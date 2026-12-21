/**
 * AJV 2020 schema registration for generated TypeSpec JSON Schema.
 * Normative publication policy: artifacts/rollout/schema-validator-gate.md
 * (Consumer conformance). Independent of the Rust probe and lewo_tests store;
 * alignment is enforced by schema_registration contract tests.
 */
import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import type { AnySchema, AnySchemaObject } from "ajv/dist/types";

type LoadedSchema = AnySchemaObject & { $id?: string };

/** Eager Vite JSON imports of the committed generated schema tree (browser-safe). */
const generatedSchemaModules = import.meta.glob(
  "../../../../specs/001-language-profile-onboarding/contracts/generated/json-schema/*.json",
  { eager: true, import: "default" },
) as Record<string, LoadedSchema>;

/**
 * Generated 018 vocabulary schema tree. It shares `$id` values such as
 * `CorrelationId.json` with the 001 tree, so it is registered in its own AJV
 * instance (`createVocabularyContractAjv`), never merged.
 */
const vocabularySchemaModules = import.meta.glob(
  "../../../../specs/018-vocabulary-core/contracts/generated/json-schema/*.json",
  { eager: true, import: "default" },
) as Record<string, LoadedSchema>;

const LOCAL_SCHEME = "json-schema:///";

function basename(pathOrId: string): string {
  const normalized = pathOrId.replace(/\\/g, "/");
  const parts = normalized.split("/");
  return parts[parts.length - 1] ?? normalized;
}

function fileNameFromModulePath(modulePath: string): string {
  return basename(modulePath);
}

function toLocalUri(key: string): string {
  return key.startsWith(LOCAL_SCHEME) ? key : `${LOCAL_SCHEME}${key}`;
}

function isLocalRef(ref: string): boolean {
  return (
    !ref.startsWith("#") &&
    !ref.startsWith("http://") &&
    !ref.startsWith("https://") &&
    !ref.startsWith(LOCAL_SCHEME)
  );
}

/** Rewrite repository-relative `$ref` values to absolute local URIs (in memory only). */
function absolutizeRefs(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(absolutizeRefs);
  }
  if (value && typeof value === "object") {
    const record = value as Record<string, unknown>;
    const out: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(record)) {
      if (key === "$ref" && typeof child === "string" && isLocalRef(child)) {
        out[key] = toLocalUri(child);
      } else {
        out[key] = absolutizeRefs(child);
      }
    }
    return out;
  }
  return value;
}

export type SchemaRegistration = {
  document: LoadedSchema;
  fileName: string;
  id: string;
};

/**
 * Build registration entries from generated schema documents.
 * Policy: exact `$id`, exact filename, unique basename alias only.
 */
export function collectSchemaRegistrations(
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): SchemaRegistration[] {
  const entries: SchemaRegistration[] = [];
  for (const [modulePath, document] of Object.entries(modules)) {
    const fileName = fileNameFromModulePath(modulePath);
    const id = document.$id;
    if (typeof id !== "string" || id.trim() === "") {
      throw new Error(`generated contract schema missing required $id: ${fileName}`);
    }
    entries.push({ document, fileName, id });
  }
  return entries;
}

/**
 * Register schemas into an AJV instance using exact `$id`, exact filename, and
 * unique basename aliases. Collisions throw.
 *
 * Repository-relative `$ref` values are rewritten in memory to absolute
 * `json-schema:///` URIs so AJV never synthesizes nested `v1/v1/...` paths.
 */
export function registerGeneratedSchemas(
  ajv: Ajv2020,
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): void {
  const exactOwners = new Map<string, string>();
  const basenameOwners = new Map<string, string>();

  const claimExact = (key: string, owner: string): void => {
    const existing = exactOwners.get(key);
    if (existing != null && existing !== owner) {
      throw new Error(
        `duplicate exact schema key '${key}' claimed by '${existing}' and '${owner}'`,
      );
    }
    exactOwners.set(key, owner);
  };

  const claimBasename = (key: string, owner: string): void => {
    const existing = basenameOwners.get(key);
    if (existing != null && existing !== owner) {
      throw new Error(
        `duplicate basename alias '${key}' claimed by '${existing}' and '${owner}'`,
      );
    }
    basenameOwners.set(key, owner);
  };

  for (const entry of collectSchemaRegistrations(modules)) {
    const owner = entry.fileName;
    const idBase = basename(entry.id);

    claimExact(entry.id, owner);
    claimExact(entry.fileName, owner);
    claimBasename(idBase, owner);
    claimBasename(basename(entry.fileName), owner);

    const canonicalUri = toLocalUri(entry.id);
    const rewritten = absolutizeRefs({
      ...entry.document,
      $id: canonicalUri,
    }) as LoadedSchema;

    if (!ajv.getSchema(canonicalUri)) {
      ajv.addSchema(rewritten as AnySchema);
    }

    // Expose exact `$id`, filename, and unique basename as lookup keys.
    const aliasKeys = new Set<string>([entry.id, entry.fileName, idBase]);
    for (const alias of aliasKeys) {
      claimExact(alias, owner);
      if (!ajv.getSchema(alias)) {
        ajv.addSchema({ $ref: canonicalUri } as AnySchema, alias);
      }
    }
  }
}

/** Draft 2020-12 AJV instance with the full generated schema store pre-registered. */
export function createContractAjv(
  modules: Record<string, LoadedSchema> = generatedSchemaModules,
): Ajv2020 {
  const ajv = new Ajv2020({
    strict: true,
    allErrors: true,
    validateSchema: false,
    validateFormats: true,
  });
  addFormats(ajv);
  registerGeneratedSchemas(ajv, modules);
  return ajv;
}

/**
 * Draft 2020-12 AJV instance for the 018 vocabulary schema tree.
 * `strictTypes` is off because the generated
 * `CreateVocabularyEntryRequest.selections` places `maxProperties` beside a
 * `$ref` without a sibling `type`; that is valid 2020-12 and is still enforced.
 */
export function createVocabularyContractAjv(
  modules: Record<string, LoadedSchema> = vocabularySchemaModules,
): Ajv2020 {
  const ajv = new Ajv2020({
    strict: true,
    strictTypes: false,
    allErrors: true,
    validateSchema: false,
    validateFormats: true,
  });
  addFormats(ajv);
  registerGeneratedSchemas(ajv, modules);
  return ajv;
}

export { generatedSchemaModules, toLocalUri, vocabularySchemaModules };
