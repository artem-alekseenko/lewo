/** Types of the build-time ready checks offered by `contract-validators-plugin.ts`. */
declare module "virtual:contract-validators" {
  import type { ErrorObject } from "ajv";
  import type {
    contractSchemaIds,
    vocabularyContractSchemaIds,
  } from "@/shared/contracts/schemaIds";

  /** A standalone AJV check: returns the verdict and leaves issues in `errors`. */
  export type ContractReadyCheck = {
    (data: unknown): boolean;
    errors?: ErrorObject[] | null;
  };

  export const contractValidators: Readonly<
    Record<keyof typeof contractSchemaIds, ContractReadyCheck>
  >;
  export const vocabularyContractValidators: Readonly<
    Record<keyof typeof vocabularyContractSchemaIds, ContractReadyCheck>
  >;
}
