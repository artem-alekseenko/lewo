<script lang="ts" setup>
/**
 * Vocabulary screen shown after completed onboarding (T043, research R10).
 *
 * Composes the T041 LookupView with the T042 save service. The typed form of
 * the latest lookup travels with the save so a rejected save can return to
 * the lookup (FM-002, FM-003). Each save outcome is announced in a polite
 * live region. A saved entry, or an entry opened from the list (T056), opens
 * below the lookup, where a Draft entry can be completed (T050). A button at
 * the end opens "About the data" (T063, FR-020).
 */
import { nextTick, ref } from "vue";
import { formatMessage } from "@/shared/i18n";
import type { EntryId, LookupRequest } from "../domain/vocabulary_contract";
import type { VocabularyHome } from "../application/vocabulary_home";
import type { SaveEntryOutcome, SaveEntryService } from "../application/save_entry";
import type {
  LookupVocabularyResult,
  VocabularyApiClient,
} from "../infrastructure/vocabulary_api";
import AboutData from "./AboutData.vue";
import EntryDetail from "./EntryDetail.vue";
import LookupView, { type LookupSelection } from "./LookupView.vue";
import VocabularyList from "./VocabularyList.vue";

const props = defineProps<{
  home: VocabularyHome;
  client: VocabularyApiClient;
  saveService: SaveEntryService;
  locale?: string;
}>();

const saveStatus = ref("");
const openEntryId = ref<EntryId | undefined>(undefined);
const aboutOpen = ref(false);
const detail = ref<InstanceType<typeof EntryDetail> | null>(null);
let lastForm = "";

function t(messageId: string): string {
  return formatMessage(messageId, { locale: props.locale });
}

function lookup(request: LookupRequest): Promise<LookupVocabularyResult> {
  lastForm = request.form;
  return props.client.lookupVocabulary(request);
}

function outcomeText(outcome: SaveEntryOutcome): string {
  switch (outcome.kind) {
    case "saved":
      return t("vocabulary.meanings.saved");
    case "confirmed":
      return t("vocabulary.detail.confirmed");
    case "queued":
      return t("vocabulary.meanings.saving");
    case "return_to_lookup":
      return t(outcome.messageId);
    case "expired":
      return t("error.operation_expired");
    case "failed": {
      const code = outcome.failure.error?.code;
      return (code === undefined ? "" : t(`error.${code}`)) || t("error.temporarily_unavailable");
    }
    case "deleted":
    case "delete_failed":
      // VocabularyList announces deletions; a save never ends in one.
      return "";
  }
}

async function onOpen(entryId: EntryId): Promise<void> {
  openEntryId.value = entryId;
  await nextTick();
  detail.value?.focus();
}

/** A deleted entry leaves the detail too (US3 scenario 2). */
function onDelete(entryId: EntryId): void {
  if (openEntryId.value === entryId) {
    openEntryId.value = undefined;
  }
}

async function onSave(selection: LookupSelection): Promise<void> {
  saveStatus.value = t("vocabulary.meanings.saving");
  try {
    const outcome = await props.saveService.save({ ...selection, form: lastForm });
    saveStatus.value = outcomeText(outcome);
    if (outcome.kind === "saved") {
      openEntryId.value = outcome.entry.entryId;
    }
  } catch {
    saveStatus.value = t("error.temporarily_unavailable");
  }
}
</script>

<template>
  <section class="vocabulary-view" aria-labelledby="vocabulary-view-heading">
    <h2 id="vocabulary-view-heading">{{ t("vocabulary.heading") }}</h2>
    <LookupView
      :languages="home.languages"
      :initial-language="home.learningLanguage"
      :locale="locale"
      :lookup="lookup"
      @save="onSave"
    />
    <p class="vocabulary-view__save-status" role="status" aria-live="polite">
      {{ saveStatus }}
    </p>
    <EntryDetail
      v-if="openEntryId !== undefined"
      :key="openEntryId"
      ref="detail"
      :entry-id="openEntryId"
      :languages="home.languages"
      :locale="locale"
      :client="client"
      :save-service="saveService"
    />
    <VocabularyList
      :languages="home.languages"
      :learning-language="home.learningLanguage"
      :locale="locale"
      :client="client"
      :save-service="saveService"
      @open="onOpen"
      @delete="onDelete"
    />
    <button
      type="button"
      class="vocabulary-view__about"
      :aria-expanded="aboutOpen"
      @click="aboutOpen = !aboutOpen"
    >
      {{ t("vocabulary.about.link") }}
    </button>
    <AboutData v-if="aboutOpen" :locale="locale" :client="client" />
  </section>
</template>

<style scoped>
/* WCAG 2.2 AA 2.5.8: the button is at least 24 px tall. */
.vocabulary-view__about {
  min-block-size: 1.5rem;
  margin-block-start: 1rem;
}

.vocabulary-view__about:focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
