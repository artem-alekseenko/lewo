<script lang="ts" setup>
/**
 * Vocabulary screen shown after completed onboarding (T043, research R10).
 *
 * Composes the T041 LookupView with the T042 save service. The typed form of
 * the latest lookup travels with the save so a rejected save can return to
 * the lookup (FM-002, FM-003). Each save outcome is announced in a polite
 * live region. A saved entry opens below the lookup, where a Draft entry can be
 * completed (T050).
 */
import { ref } from "vue";
import { formatMessage } from "@/shared/i18n";
import type { LookupRequest } from "../domain/vocabulary_contract";
import type { VocabularyHome } from "../application/vocabulary_home";
import type { SaveEntryOutcome, SaveEntryService } from "../application/save_entry";
import type {
  LookupVocabularyResult,
  VocabularyApiClient,
} from "../infrastructure/vocabulary_api";
import EntryDetail from "./EntryDetail.vue";
import LookupView, { type LookupSelection } from "./LookupView.vue";

const props = defineProps<{
  home: VocabularyHome;
  client: VocabularyApiClient;
  saveService: SaveEntryService;
  locale?: string;
}>();

const saveStatus = ref("");
const savedEntryId = ref<string | undefined>(undefined);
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
  }
}

async function onSave(selection: LookupSelection): Promise<void> {
  saveStatus.value = t("vocabulary.meanings.saving");
  try {
    const outcome = await props.saveService.save({ ...selection, form: lastForm });
    saveStatus.value = outcomeText(outcome);
    if (outcome.kind === "saved") {
      savedEntryId.value = outcome.entry.entryId;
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
      v-if="savedEntryId !== undefined"
      :key="savedEntryId"
      :entry-id="savedEntryId"
      :languages="home.languages"
      :locale="locale"
      :client="client"
      :save-service="saveService"
    />
  </section>
</template>
