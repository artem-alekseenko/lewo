/** Conformance tests for artifacts/rollout/schema-validator-gate.md (Consumer conformance). */
import { describe, expect, it } from "vitest";
import Ajv2020 from "ajv/dist/2020.js";
import addFormats from "ajv-formats";
import {
  collectSchemaRegistrations,
  createContractAjv,
  registerGeneratedSchemas,
} from "@/shared/contracts/loadSchemas";
import { contractSchemaIds } from "@/shared/contracts/schemaIds";

describe("generated schema registration policy", () => {
  it("requires generated $id on every schema document", () => {
    expect(() =>
      registerGeneratedSchemas(new Ajv2020(), {
        "Missing.json": { type: "object" },
      }),
    ).toThrow(/missing required \$id/i);
  });

  it("throws on duplicate exact key with conflicting owners", () => {
    const ajv = new Ajv2020();
    addFormats(ajv);
    expect(() =>
      registerGeneratedSchemas(ajv, {
        "A.json": { $id: "shared-id.json", type: "string" },
        "B.json": { $id: "shared-id.json", type: "number" },
      }),
    ).toThrow(/duplicate exact schema key/i);
  });

  it("throws on duplicate identical exact key with distinct owners", () => {
    const ajv = new Ajv2020();
    addFormats(ajv);
    const identicalSchema = {
      $id: "shared.schema.json",
      type: "object",
      properties: { ok: { type: "boolean" } },
      required: ["ok"],
    };
    expect(() =>
      registerGeneratedSchemas(ajv, {
        "OwnerA.json": identicalSchema,
        "OwnerB.json": { ...identicalSchema },
      }),
    ).toThrow(/duplicate exact schema key 'shared\.schema\.json' claimed by 'OwnerA\.json' and 'OwnerB\.json'/);
  });

  it("throws on duplicate basename alias across distinct $id values", () => {
    const ajv = new Ajv2020();
    addFormats(ajv);
    expect(() =>
      registerGeneratedSchemas(ajv, {
        "A.json": { $id: "v1/shared-base.json", type: "string" },
        "B.json": { $id: "v2/shared-base.json", type: "number" },
      }),
    ).toThrow(/duplicate basename alias/i);
  });

  it("resolves schemas by exact generated $id", () => {
    const ajv = createContractAjv();
    const validate = ajv.getSchema(contractSchemaIds.accountAccessUnavailableError);
    expect(validate).toBeTypeOf("function");
    expect(
      validate?.({
        code: "account_access_unavailable",
        messageId: "error.account_access_unavailable",
        correlationId: "00000000-0000-4000-8000-000000000001",
        context: { retryable: false },
      }),
    ).toBe(true);
  });

  it("resolves relative generated $ref via filename/basename aliases", () => {
    const ajv = createContractAjv();
    const validate = ajv.getSchema(contractSchemaIds.screenDocument);
    expect(validate).toBeTypeOf("function");
    // Building the ScreenDocument validator exercises relative $ref resolution
    // across the generated flat schema store.
    expect(collectSchemaRegistrations().length).toBeGreaterThan(50);
  });

  it("does not register synthetic nested v1/v1 aliases", () => {
    const ajv = createContractAjv();
    expect(ajv.getSchema("v1/v1/CorrelationId.json")).toBeUndefined();
    expect(ajv.getSchema("v1/v1/v1/CorrelationId.json")).toBeUndefined();
    expect(ajv.getSchema("CorrelationId.json")).toBeTypeOf("function");
  });
});
