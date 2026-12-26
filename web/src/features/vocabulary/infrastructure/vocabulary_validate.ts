/**
 * Validation of vocabulary v1 wire values (T039).
 *
 * Uses the build-time ready checks of the generated 018 schema tree
 * (`virtual:contract-validators`, FR-006); that tree is kept apart from the
 * 001 tree because both share `$id` values such as `CorrelationId.json`.
 */

import { vocabularyContractValidators } from "virtual:contract-validators";
import type { vocabularyContractSchemaIds } from "@/shared/contracts/schemaIds";
import type { ContractParseResult } from "@/shared/contracts/types";
import { checkWith } from "@/shared/contracts/validate";
import type {
  ConfirmVocabularySenseRequest,
  CreateVocabularyEntryRequest,
  DataSourceList,
  LookupRequest,
  LookupResult,
  VocabularyApiError,
  VocabularyEntry,
  VocabularyEntryDetail,
  VocabularyEntryList,
} from "../domain/vocabulary_contract";

function validateVocabulary<T>(
  schemaKey: keyof typeof vocabularyContractSchemaIds,
  value: unknown,
): ContractParseResult<T> {
  return checkWith<T>(vocabularyContractValidators[schemaKey], value);
}

export function parseLookupRequest(value: unknown): ContractParseResult<LookupRequest> {
  return validateVocabulary("lookupRequest", value);
}

export function parseLookupResult(value: unknown): ContractParseResult<LookupResult> {
  return validateVocabulary("lookupResult", value);
}

export function parseCreateVocabularyEntryRequest(
  value: unknown,
): ContractParseResult<CreateVocabularyEntryRequest> {
  return validateVocabulary("createVocabularyEntryRequest", value);
}

export function parseVocabularyEntry(
  value: unknown,
): ContractParseResult<VocabularyEntry> {
  return validateVocabulary("vocabularyEntry", value);
}

export function parseVocabularyEntryDetail(
  value: unknown,
): ContractParseResult<VocabularyEntryDetail> {
  return validateVocabulary("vocabularyEntryDetail", value);
}

export function parseVocabularyEntryList(
  value: unknown,
): ContractParseResult<VocabularyEntryList> {
  return validateVocabulary("vocabularyEntryList", value);
}

export function parseConfirmVocabularySenseRequest(
  value: unknown,
): ContractParseResult<ConfirmVocabularySenseRequest> {
  return validateVocabulary("confirmVocabularySenseRequest", value);
}

export function parseDataSourceList(value: unknown): ContractParseResult<DataSourceList> {
  return validateVocabulary("dataSourceList", value);
}

export function parseVocabularyApiError(
  value: unknown,
): ContractParseResult<VocabularyApiError> {
  return validateVocabulary("vocabularyApiError", value);
}
