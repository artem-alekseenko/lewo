/**
 * Account-bound vocabulary composition (T043).
 *
 * AccountGate unmounts its slot on every authentication-session change
 * (sign-out, sign-in, account switch), so one VocabularyGate lifetime is one
 * verified account session. Every vocabulary request in that lifetime,
 * including queued save submissions, goes through this session's token
 * provider. After `close()` it fails closed: no token is acquired, so a
 * still-running queue drain cannot submit an operation with another account's
 * credentials. Such a save fails like an auth pause and stays queued, with the
 * same operation id, in its original account's queue (FM-001).
 */

import {
  AuthTokenProviderError,
  type AuthTokenProvider,
} from "@/app/auth/auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import {
  createVocabularyApiClient,
  type VocabularyApiClient,
} from "../infrastructure/vocabulary_api";
import {
  createSaveEntryService,
  type SaveEntryService,
  type VocabularyQueuePersistence,
} from "./save_entry";

export type VocabularyAccountSessionOptions = {
  readonly tokens: AuthTokenProvider;
  readonly fetch?: typeof fetch;
  readonly origin?: string;
  /** Queue storage; production uses IndexedDB. */
  readonly persistence?: VocabularyQueuePersistence;
};

export type VocabularyAccountSession = {
  readonly api: AuthenticatedApiClient;
  readonly client: VocabularyApiClient;
  /** Save queue for the binding this session resolved. */
  createSaveService(accountBindingId: string): SaveEntryService;
  /** End the account session; later token acquisition fails closed. */
  close(): void;
};

export function openVocabularyAccountSession(
  options: VocabularyAccountSessionOptions,
): VocabularyAccountSession {
  let closed = false;

  async function scoped(acquire: () => Promise<string>): Promise<string> {
    if (closed) {
      throw new AuthTokenProviderError("authentication_required");
    }
    const token = await acquire();
    // The session may have ended while the provider was answering.
    if (closed) {
      throw new AuthTokenProviderError("authentication_required");
    }
    return token;
  }

  const tokens: AuthTokenProvider = {
    getValidIdToken: () => scoped(() => options.tokens.getValidIdToken()),
    refresh: () => scoped(() => options.tokens.refresh()),
  };
  const api = new AuthenticatedApiClient({
    auth: tokens,
    ...(options.fetch === undefined ? {} : { fetch: options.fetch }),
    ...(options.origin === undefined ? {} : { origin: options.origin }),
  });
  const client = createVocabularyApiClient(api);

  return {
    api,
    client,
    createSaveService(accountBindingId) {
      return createSaveEntryService({
        accountBindingId,
        createEntry: (request) => client.createVocabularyEntry(request),
        confirmSense: (entryId, request) => client.confirmVocabularySense(entryId, request),
        deleteEntry: (entryId, operationId) => client.deleteVocabularyEntry(entryId, operationId),
        ...(options.persistence === undefined ? {} : { persistence: options.persistence }),
      });
    },
    close() {
      closed = true;
    },
  };
}
