<script lang="ts" setup>
/**
 * Small view switch between onboarding and vocabulary (T043, research R9, R10).
 *
 * The default slot (onboarding) renders first and stays until the vocabulary
 * API is available and the user has completed onboarding. The slot receives
 * `recheck`, which onboarding calls on completion. No router is introduced.
 *
 * AccountGate remounts this gate for every authentication session. Unmounting
 * closes the account session, so queued saves never use another account's
 * credentials and stay in their original account's queue.
 *
 * Before it creates the save service, the gate deletes the queues of all other
 * accounts (FR-005). A failed deletion still opens the vocabulary.
 */
import { onBeforeUnmount, onMounted, shallowRef } from "vue";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import { resolveVocabularyHome, type VocabularyHome } from "../application/vocabulary_home";
import {
  createIdbVocabularyQueuePersistence,
  type SaveEntryService,
  type VocabularyQueuePersistence,
} from "../application/save_entry";
import { openVocabularyAccountSession } from "../application/account_session";
import type { VocabularyApiClient } from "../infrastructure/vocabulary_api";
import VocabularyView from "./VocabularyView.vue";

const props = defineProps<{
  tokens: AuthTokenProvider;
  fetch?: typeof fetch;
  origin?: string;
  /** Queue storage; production uses IndexedDB. */
  persistence?: VocabularyQueuePersistence;
}>();

defineSlots<{ default(props: { recheck: () => Promise<void> }): unknown }>();

type ShownVocabulary = {
  readonly home: VocabularyHome;
  readonly client: VocabularyApiClient;
  readonly saveService: SaveEntryService;
};

const persistence = props.persistence ?? createIdbVocabularyQueuePersistence();
const session = openVocabularyAccountSession({
  tokens: props.tokens,
  persistence,
  ...(props.fetch === undefined ? {} : { fetch: props.fetch }),
  ...(props.origin === undefined ? {} : { origin: props.origin }),
});
const shown = shallowRef<ShownVocabulary | undefined>(undefined);
let sequence = 0;

async function recheck(): Promise<void> {
  if (shown.value !== undefined) {
    return;
  }
  const current = ++sequence;
  const home = await resolveVocabularyHome(session.api);
  if (current !== sequence || home === undefined) {
    return;
  }
  await persistence.deleteAllExcept(home.accountBindingId).catch(() => undefined);
  if (current !== sequence) {
    return;
  }
  shown.value = {
    home,
    client: session.client,
    saveService: session.createSaveService(home.accountBindingId),
  };
}

onMounted(() => {
  void recheck();
});

onBeforeUnmount(() => {
  sequence += 1;
  session.close();
});
</script>

<template>
  <VocabularyView
    v-if="shown !== undefined"
    :home="shown.home"
    :client="shown.client"
    :save-service="shown.saveService"
  />
  <slot v-else :recheck="recheck" />
</template>
