/**
 * Vocabulary API client (T039, T050, T056, T063).
 *
 * TypeSpec operations (contracts/README.md):
 * POST `/api/v1/vocabulary/lookups`  → 200 LookupResult
 * POST `/api/v1/vocabulary/entries`  → 201 VocabularyEntry (replay: 200, same body)
 * GET  `/api/v1/vocabulary/entries?cursor` → 200 VocabularyEntryList
 * GET  `/api/v1/vocabulary/entries/{entryId}` → 200 VocabularyEntryDetail
 * DELETE `/api/v1/vocabulary/entries/{entryId}` → 204
 * POST `/api/v1/vocabulary/entries/{entryId}/selections` → 200 VocabularyEntry
 * GET  `/api/v1/vocabulary/data-sources` → 200 DataSourceList
 *
 * Request bodies are validated against the generated request schemas and
 * limited to 16 KiB (spec FR-001 limits) before fetch. Every response body is
 * validated against its generated schema; a body that does not match is
 * rejected and never returned as data. Auth and transport failures from
 * AuthenticatedApiClient, including a response body that cannot be read,
 * propagate fail-closed.
 */

import type { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import type { ContractIssue, ContractParseResult } from "@/shared/contracts/types";
import type {
  DataSourceList,
  EntryId,
  LookupResult,
  OperationId,
  VocabularyApiError,
  VocabularyEntry,
  VocabularyEntryDetail,
  VocabularyEntryList,
} from "../domain/vocabulary_contract";
import {
  parseConfirmVocabularySenseRequest,
  parseCreateVocabularyEntryRequest,
  parseDataSourceList,
  parseLookupRequest,
  parseLookupResult,
  parseVocabularyApiError,
  parseVocabularyEntry,
  parseVocabularyEntryDetail,
  parseVocabularyEntryList,
} from "./vocabulary_validate";

export const VOCABULARY_LOOKUPS_PATH = "/api/v1/vocabulary/lookups";
export const VOCABULARY_ENTRIES_PATH = "/api/v1/vocabulary/entries";
export const VOCABULARY_DATA_SOURCES_PATH = "/api/v1/vocabulary/data-sources";

/** Carries the operation id of a request without a body (FR-006). */
export const OPERATION_ID_HEADER = "Lewo-Operation-Id";

/** Spec FR-001 limits: a request body is at most 16 KiB. */
export const MAX_VOCABULARY_REQUEST_BYTES = 16 * 1024;

export const VOCABULARY_API_FAILURE_REASONS = [
  "invalid_request",
  "oversized_request",
  "invalid_response",
  "invalid_error",
  "api_error",
] as const;

export type VocabularyApiFailureReason = (typeof VOCABULARY_API_FAILURE_REASONS)[number];

export type VocabularyApiFailure = {
  readonly ok: false;
  readonly reason: VocabularyApiFailureReason;
  readonly status?: number;
  readonly error?: VocabularyApiError;
  readonly issues?: readonly ContractIssue[];
};

export type LookupVocabularyResult =
  | { readonly ok: true; readonly result: LookupResult }
  | VocabularyApiFailure;

export type CreateVocabularyEntryResult =
  | { readonly ok: true; readonly entry: VocabularyEntry; readonly replayed: boolean }
  | VocabularyApiFailure;

export type GetVocabularyEntryResult =
  | { readonly ok: true; readonly entry: VocabularyEntryDetail }
  | VocabularyApiFailure;

export type ListVocabularyEntriesResult =
  | { readonly ok: true; readonly page: VocabularyEntryList }
  | VocabularyApiFailure;

export type DeleteVocabularyEntryResult = { readonly ok: true } | VocabularyApiFailure;

export type ConfirmVocabularySenseResult =
  | { readonly ok: true; readonly entry: VocabularyEntry }
  | VocabularyApiFailure;

export type ListDataSourcesResult =
  | { readonly ok: true; readonly sources: DataSourceList["sources"] }
  | VocabularyApiFailure;

const encoder = new TextEncoder();

function rejected(
  reason: VocabularyApiFailureReason,
  extras: Omit<VocabularyApiFailure, "ok" | "reason"> = {},
): VocabularyApiFailure {
  return { ok: false, reason, ...extras };
}

function prepareBody(
  request: unknown,
  parse: (value: unknown) => ContractParseResult<unknown>,
): { ok: true; json: string } | { ok: false; failure: VocabularyApiFailure } {
  const parsed = parse(request);
  if (!parsed.ok) {
    return { ok: false, failure: rejected("invalid_request", { issues: parsed.issues }) };
  }
  let json: string;
  try {
    json = JSON.stringify(parsed.value);
  } catch {
    return { ok: false, failure: rejected("invalid_request") };
  }
  if (encoder.encode(json).byteLength > MAX_VOCABULARY_REQUEST_BYTES) {
    return { ok: false, failure: rejected("oversized_request") };
  }
  return { ok: true, json };
}

/**
 * A body that cannot be read (connection lost mid-response) is a transport
 * failure and rejects like a failed fetch, so a queued save keeps its id
 * (FM-001). Only a body that was read but is not JSON is a contract failure.
 */
async function readJson(response: Response): Promise<{ ok: true; value: unknown } | { ok: false }> {
  const text = await response.text();
  try {
    return { ok: true, value: JSON.parse(text) as unknown };
  } catch {
    return { ok: false };
  }
}

async function mapErrorResponse(response: Response): Promise<VocabularyApiFailure> {
  const status = response.status;
  const body = await readJson(response);
  if (!body.ok) {
    return rejected("invalid_error", { status });
  }
  const parsed = parseVocabularyApiError(body.value);
  if (!parsed.ok) {
    return rejected("invalid_error", { status, issues: parsed.issues });
  }
  return rejected("api_error", { status, error: parsed.value });
}

async function parseSuccessBody<T>(
  response: Response,
  parse: (value: unknown) => ContractParseResult<T>,
): Promise<{ ok: true; value: T } | VocabularyApiFailure> {
  const status = response.status;
  const body = await readJson(response);
  if (!body.ok) {
    return rejected("invalid_response", { status });
  }
  const parsed = parse(body.value);
  if (!parsed.ok) {
    return rejected("invalid_response", { status, issues: parsed.issues });
  }
  return { ok: true, value: parsed.value };
}

function postJson(api: AuthenticatedApiClient, path: string, json: string): Promise<Response> {
  return api.request(path, {
    method: "POST",
    headers: { Accept: "application/json", "Content-Type": "application/json" },
    body: json,
  });
}

/** POST a LookupRequest; typed text travels only in the body. */
export async function lookupVocabulary(
  api: AuthenticatedApiClient,
  request: unknown,
): Promise<LookupVocabularyResult> {
  const prepared = prepareBody(request, parseLookupRequest);
  if (!prepared.ok) {
    return prepared.failure;
  }
  const response = await postJson(api, VOCABULARY_LOOKUPS_PATH, prepared.json);
  if (response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseLookupResult);
  return parsed.ok ? { ok: true, result: parsed.value } : parsed;
}

/** POST a CreateVocabularyEntryRequest; a 200 replay returns the original entry. */
export async function createVocabularyEntry(
  api: AuthenticatedApiClient,
  request: unknown,
): Promise<CreateVocabularyEntryResult> {
  const prepared = prepareBody(request, parseCreateVocabularyEntryRequest);
  if (!prepared.ok) {
    return prepared.failure;
  }
  const response = await postJson(api, VOCABULARY_ENTRIES_PATH, prepared.json);
  if (response.status !== 201 && response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseVocabularyEntry);
  return parsed.ok
    ? { ok: true, entry: parsed.value, replayed: response.status === 200 }
    : parsed;
}

function entryPath(entryId: EntryId): string {
  return `${VOCABULARY_ENTRIES_PATH}/${encodeURIComponent(entryId)}`;
}

/** GET one page of entries, newest first; the server caps a page at 50 (FR-007). */
export async function listVocabularyEntries(
  api: AuthenticatedApiClient,
  cursor?: string,
): Promise<ListVocabularyEntriesResult> {
  const query = cursor === undefined ? "" : `?cursor=${encodeURIComponent(cursor)}`;
  const response = await api.request(`${VOCABULARY_ENTRIES_PATH}${query}`, {
    method: "GET",
    headers: { Accept: "application/json" },
  });
  if (response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseVocabularyEntryList);
  return parsed.ok ? { ok: true, page: parsed.value } : parsed;
}

/** DELETE an entry; a repeat or an already deleted entry also returns 204 (FR-008). */
export async function deleteVocabularyEntry(
  api: AuthenticatedApiClient,
  entryId: EntryId,
  operationId: OperationId,
): Promise<DeleteVocabularyEntryResult> {
  const response = await api.request(entryPath(entryId), {
    method: "DELETE",
    headers: { Accept: "application/json", [OPERATION_ID_HEADER]: operationId },
  });
  return response.status === 204 ? { ok: true } : mapErrorResponse(response);
}

/** GET an entry with the senses that can complete it (FR-019). */
export async function getVocabularyEntry(
  api: AuthenticatedApiClient,
  entryId: EntryId,
): Promise<GetVocabularyEntryResult> {
  const response = await api.request(entryPath(entryId), {
    method: "GET",
    headers: { Accept: "application/json" },
  });
  if (response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseVocabularyEntryDetail);
  return parsed.ok ? { ok: true, entry: parsed.value } : parsed;
}

/** POST a ConfirmVocabularySenseRequest; a replay returns the original result. */
export async function confirmVocabularySense(
  api: AuthenticatedApiClient,
  entryId: EntryId,
  request: unknown,
): Promise<ConfirmVocabularySenseResult> {
  const prepared = prepareBody(request, parseConfirmVocabularySenseRequest);
  if (!prepared.ok) {
    return prepared.failure;
  }
  const response = await postJson(api, `${entryPath(entryId)}/selections`, prepared.json);
  if (response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseVocabularyEntry);
  return parsed.ok ? { ok: true, entry: parsed.value } : parsed;
}

/** GET the enabled sources with their active versions (FR-020). */
export async function listDataSources(
  api: AuthenticatedApiClient,
): Promise<ListDataSourcesResult> {
  const response = await api.request(VOCABULARY_DATA_SOURCES_PATH, {
    method: "GET",
    headers: { Accept: "application/json" },
  });
  if (response.status !== 200) {
    return mapErrorResponse(response);
  }
  const parsed = await parseSuccessBody(response, parseDataSourceList);
  return parsed.ok ? { ok: true, sources: parsed.value.sources } : parsed;
}

export type VocabularyApiClient = {
  lookupVocabulary(request: unknown): Promise<LookupVocabularyResult>;
  createVocabularyEntry(request: unknown): Promise<CreateVocabularyEntryResult>;
  listVocabularyEntries(cursor?: string): Promise<ListVocabularyEntriesResult>;
  getVocabularyEntry(entryId: EntryId): Promise<GetVocabularyEntryResult>;
  deleteVocabularyEntry(
    entryId: EntryId,
    operationId: OperationId,
  ): Promise<DeleteVocabularyEntryResult>;
  confirmVocabularySense(
    entryId: EntryId,
    request: unknown,
  ): Promise<ConfirmVocabularySenseResult>;
  listDataSources(): Promise<ListDataSourcesResult>;
};

export function createVocabularyApiClient(api: AuthenticatedApiClient): VocabularyApiClient {
  return {
    lookupVocabulary(request) {
      return lookupVocabulary(api, request);
    },
    createVocabularyEntry(request) {
      return createVocabularyEntry(api, request);
    },
    listVocabularyEntries(cursor) {
      return listVocabularyEntries(api, cursor);
    },
    getVocabularyEntry(entryId) {
      return getVocabularyEntry(api, entryId);
    },
    deleteVocabularyEntry(entryId, operationId) {
      return deleteVocabularyEntry(api, entryId, operationId);
    },
    confirmVocabularySense(entryId, request) {
      return confirmVocabularySense(api, entryId, request);
    },
    listDataSources() {
      return listDataSources(api);
    },
  };
}
