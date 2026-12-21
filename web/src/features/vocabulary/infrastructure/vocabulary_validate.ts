/**
 * AJV validation of vocabulary v1 wire values (T039).
 *
 * Uses the shared contract loader with the generated 018 schema tree in its own
 * AJV instance, because 018 and 001 share `$id` values such as
 * `CorrelationId.json`.
 */

import { createVocabularyContractAjv, toLocalUri } from "@/shared/contracts/loadSchemas";
import {
  vocabularyContractSchemaIds,
  type VocabularyContractSchemaId,
} from "@/shared/contracts/schemaIds";
import type { ContractParseResult } from "@/shared/contracts/types";
import { toIssues } from "@/shared/contracts/validate";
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

const vocabularyAjv = createVocabularyContractAjv();

function validateVocabulary<T>(
  schemaId: VocabularyContractSchemaId,
  value: unknown,
): ContractParseResult<T> {
  const validate =
    vocabularyAjv.getSchema(schemaId) ?? vocabularyAjv.getSchema(toLocalUri(schemaId));
  if (!validate) {
    throw new Error(`Vocabulary contract schema not registered: ${schemaId}`);
  }
  if (!validate(value)) {
    return { ok: false, issues: toIssues(validate.errors) };
  }
  return { ok: true, value: value as T };
}

export function parseLookupRequest(value: unknown): ContractParseResult<LookupRequest> {
  return validateVocabulary(vocabularyContractSchemaIds.lookupRequest, value);
}

export function parseLookupResult(value: unknown): ContractParseResult<LookupResult> {
  return validateVocabulary(vocabularyContractSchemaIds.lookupResult, value);
}

export function parseCreateVocabularyEntryRequest(
  value: unknown,
): ContractParseResult<CreateVocabularyEntryRequest> {
  return validateVocabulary(vocabularyContractSchemaIds.createVocabularyEntryRequest, value);
}

export function parseVocabularyEntry(
  value: unknown,
): ContractParseResult<VocabularyEntry> {
  return validateVocabulary(vocabularyContractSchemaIds.vocabularyEntry, value);
}

export function parseVocabularyEntryDetail(
  value: unknown,
): ContractParseResult<VocabularyEntryDetail> {
  return validateVocabulary(vocabularyContractSchemaIds.vocabularyEntryDetail, value);
}

export function parseVocabularyEntryList(
  value: unknown,
): ContractParseResult<VocabularyEntryList> {
  return validateVocabulary(vocabularyContractSchemaIds.vocabularyEntryList, value);
}

export function parseConfirmVocabularySenseRequest(
  value: unknown,
): ContractParseResult<ConfirmVocabularySenseRequest> {
  return validateVocabulary(vocabularyContractSchemaIds.confirmVocabularySenseRequest, value);
}

export function parseDataSourceList(value: unknown): ContractParseResult<DataSourceList> {
  return validateVocabulary(vocabularyContractSchemaIds.dataSourceList, value);
}

export function parseVocabularyApiError(
  value: unknown,
): ContractParseResult<VocabularyApiError> {
  return validateVocabulary(vocabularyContractSchemaIds.vocabularyApiError, value);
}
