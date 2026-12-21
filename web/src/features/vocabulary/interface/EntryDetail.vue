<script lang="ts" setup>
/**
 * Saved entry detail with Draft completion (T050, FR-019, FR-024).
 *
 * - Shows the Ready or Draft status and the missing languages.
 * - A missing language with a served sense offers a confirm action. The
 *   confirmation goes through the account's offline queue with its operation id.
 *   While one of this entry's confirmations is queued, the queue is replayed
 *   after its backoff, also when the detail is opened again.
 * - A selected sense that became `withdrawn` stays and shows a notice.
 * - Attribution links sit next to every piece of dictionary text (FR-020).
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import {
  formatMessage,
  resolvePresentationLocale,
  type MessageArgument,
} from "@/shared/i18n";
import {
  retryBackoffMs,
  type QueuedConfirm,
  type QueuedOperation,
  type SaveEntryOutcome,
  type SaveEntryService,
} from "../application/save_entry";
import type {
  EntryId,
  LanguageTag,
  SenseId,
  SenseView,
  VocabularyEntryDetail,
} from "../domain/vocabulary_contract";
import type {
  VocabularyApiClient,
  VocabularyApiFailure,
} from "../infrastructure/vocabulary_api";
import type { LookupLanguage } from "./LookupView.vue";

const props = defineProps<{
  entryId: EntryId;
  /** The user's LanguageSet in display order. */
  languages: readonly LookupLanguage[];
  locale?: string;
  client: Pick<VocabularyApiClient, "getVocabularyEntry">;
  saveService: Pick<SaveEntryService, "confirm" | "replay" | "pending">;
}>();

const idPrefix = "vocabulary-detail";

const heading = ref<HTMLElement | null>(null);
const detail = shallowRef<VocabularyEntryDetail | undefined>(undefined);
const queued = shallowRef<readonly QueuedConfirm[]>([]);
const confirming = ref(false);
const statusText = ref("");
/** Senses the user picked instead of the first offered one. */
const chosen = ref<Record<LanguageTag, SenseId>>({});
let mounted = true;
let loadSequence = 0;
let retryTimer: ReturnType<typeof setTimeout> | undefined;

function t(messageId: string, args: readonly MessageArgument[] = []): string {
  return formatMessage(messageId, { locale: props.locale, arguments: args });
}

function text(name: string, value: string): MessageArgument {
  return { kind: "text", name, value };
}

type DetailRow = {
  readonly tag: LanguageTag;
  readonly name: string;
  readonly autonym: string;
  /** An entry may keep a language that has left the user's set. */
  readonly direction: "ltr" | "rtl" | "auto";
  /** The selected sense, or the offered sense to confirm. */
  readonly sense: SenseView | undefined;
  /** Served senses for a missing language; empty for a selected one. */
  readonly offered: readonly SenseView[];
  readonly queued: boolean;
};

const rows = computed((): readonly DetailRow[] => {
  const entry = detail.value;
  if (entry === undefined) {
    return [];
  }
  const entryTags = [...Object.keys(entry.selections), ...entry.missingLanguages];
  const setTags = props.languages.map((item) => item.tag);
  const tags = [
    ...setTags.filter((tag) => entryTags.includes(tag)),
    ...entryTags.filter((tag) => !setTags.includes(tag)),
  ];
  return tags.map((tag) => {
    const language = props.languages.find((item) => item.tag === tag);
    const selected = entry.selections[tag];
    const offered = selected === undefined ? (entry.availableForMissing[tag] ?? []) : [];
    return {
      tag,
      name: language?.name ?? tag,
      autonym: language?.autonym ?? tag,
      direction: language?.direction ?? "auto",
      sense:
        selected ?? offered.find((sense) => sense.senseId === chosen.value[tag]) ?? offered[0],
      offered,
      queued: queued.value.some((op) => op.request.language === tag),
    };
  });
});

const missingNames = computed(() =>
  new Intl.ListFormat(resolvePresentationLocale(props.locale)).format(
    rows.value
      .filter((row) => detail.value?.missingLanguages.includes(row.tag))
      .map((row) => row.name),
  ),
);

function failureText(failure: VocabularyApiFailure | undefined): string {
  const code = failure?.error?.code;
  return (code === undefined ? "" : t(`error.${code}`)) || t("error.temporarily_unavailable");
}

async function load(): Promise<void> {
  const sequence = ++loadSequence;
  const response = await props.client.getVocabularyEntry(props.entryId).catch(() => undefined);
  if (!mounted || sequence !== loadSequence) {
    return;
  }
  if (response?.ok) {
    detail.value = response.entry;
  } else if (detail.value === undefined) {
    statusText.value = failureText(response);
  }
}

/** Read this entry's queued confirmations and schedule their next replay. */
async function readQueue(): Promise<void> {
  const operations: readonly QueuedOperation[] = await props.saveService
    .pending()
    .catch(() => []);
  if (!mounted) {
    return;
  }
  queued.value = operations.filter(
    (op): op is QueuedConfirm => op.kind === "confirm" && op.entryId === props.entryId,
  );
  clearTimeout(retryTimer);
  const next = queued.value[0];
  if (next !== undefined) {
    retryTimer = setTimeout(() => void replayQueued(), retryBackoffMs(next.attempts));
  }
}

async function apply(outcome: SaveEntryOutcome): Promise<void> {
  if (!mounted) {
    return;
  }
  switch (outcome.kind) {
    case "saved":
    case "confirmed":
      statusText.value = t("vocabulary.detail.confirmed");
      if (detail.value !== undefined) {
        // A load still in flight may predate this confirmation.
        loadSequence += 1;
        detail.value = { ...detail.value, ...outcome.entry };
      }
      return;
    case "queued":
      statusText.value = t("vocabulary.detail.confirming");
      return;
    case "return_to_lookup":
      statusText.value = t(outcome.messageId);
      break;
    case "expired":
      statusText.value = t("error.operation_expired");
      break;
    case "failed":
      statusText.value = failureText(outcome.failure);
      break;
  }
  // The offered senses may be out of date after a rejection.
  await load();
}

async function replayQueued(): Promise<void> {
  const before = queued.value;
  if (before.length === 0) {
    return;
  }
  const outcomes = await props.saveService.replay().catch(() => []);
  await readQueue();
  for (const op of before) {
    const outcome = outcomes.find((item) => item.operationId === op.operationId);
    if (outcome !== undefined) {
      await apply(outcome);
    } else if (!queued.value.some((item) => item.operationId === op.operationId)) {
      // Another replay of the shared queue settled it.
      await load();
    }
  }
}

async function onConfirm(row: DetailRow): Promise<void> {
  const entry = detail.value;
  if (entry === undefined || row.sense === undefined || confirming.value) {
    return;
  }
  confirming.value = true;
  statusText.value = t("vocabulary.detail.confirming");
  try {
    const outcome = await props.saveService.confirm({
      entryId: entry.entryId,
      language: row.tag,
      senseId: row.sense.senseId,
      lookup: {
        language: entry.typedLanguage,
        form: entry.selections[entry.typedLanguage]?.displayForm ?? "",
      },
    });
    await readQueue();
    await apply(outcome);
  } catch {
    statusText.value = t("error.temporarily_unavailable");
  } finally {
    confirming.value = false;
  }
  await nextTick();
  // The confirm button that had focus is gone; keep the keyboard position.
  if (mounted && document.activeElement === document.body) {
    heading.value?.focus();
  }
}

function onChoose(tag: LanguageTag, event: Event): void {
  chosen.value = { ...chosen.value, [tag]: (event.target as HTMLSelectElement).value };
}

/** Move keyboard focus here when the entry is opened from the list. */
defineExpose({ focus: () => heading.value?.focus() });

onMounted(async () => {
  await load();
  await readQueue();
  if (queued.value.length > 0) {
    statusText.value = t("vocabulary.detail.confirming");
    await replayQueued();
  }
});

onBeforeUnmount(() => {
  mounted = false;
  clearTimeout(retryTimer);
});
</script>

<template>
  <section class="vocabulary-detail" :aria-labelledby="`${idPrefix}-heading`">
    <h2
      :id="`${idPrefix}-heading`"
      ref="heading"
      class="vocabulary-detail__heading"
      tabindex="-1"
    >
      {{ t("vocabulary.detail.heading") }}
    </h2>

    <template v-if="detail !== undefined">
      <p class="vocabulary-detail__entry-status">
        {{ t(`vocabulary.meanings.status_${detail.status}`) }}
      </p>
      <p class="vocabulary-detail__gloss" lang="en" dir="ltr">{{ detail.glossEn }}</p>
      <p v-if="detail.missingLanguages.length > 0" class="vocabulary-detail__missing">
        {{ t("vocabulary.missing.heading") }}: {{ missingNames }}
      </p>

      <ul class="vocabulary-detail__languages">
        <li v-for="row in rows" :key="row.tag" :data-language="row.tag">
          <component
            :is="row.offered.length > 0 ? 'label' : 'span'"
            :for="row.offered.length > 0 ? `${idPrefix}-sense-${row.tag}` : undefined"
          >
            {{ t("vocabulary.meanings.translation_label", [text("language", row.name)]) }}
            <span :lang="row.tag" :dir="row.direction">({{ row.autonym }})</span>
          </component>

          <template v-if="row.offered.length > 0">
            <select
              :id="`${idPrefix}-sense-${row.tag}`"
              :lang="row.tag"
              :dir="row.direction"
              :value="row.sense?.senseId"
              :disabled="confirming || row.queued"
              @change="onChoose(row.tag, $event)"
            >
              <option v-for="sense in row.offered" :key="sense.senseId" :value="sense.senseId">
                {{ sense.displayForm }}
              </option>
            </select>
            <button
              type="button"
              class="vocabulary-detail__confirm"
              :disabled="confirming || row.queued"
              @click="onConfirm(row)"
            >
              {{ t("vocabulary.detail.confirm", [text("language", row.name)]) }}
            </button>
          </template>
          <span
            v-else-if="row.sense !== undefined"
            class="vocabulary-detail__form"
            :lang="row.tag"
            :dir="row.direction"
          >{{ row.sense.displayForm }}</span>

          <p v-if="row.sense?.status === 'withdrawn'" class="vocabulary-detail__withdrawn">
            {{ t("vocabulary.detail.withdrawn") }}
          </p>

          <ul
            v-if="row.sense !== undefined && row.sense.attribution.length > 0"
            class="vocabulary-detail__attribution"
          >
            <li v-for="attribution in row.sense.attribution" :key="attribution.sourceId">
              <a :href="attribution.entryUrl" rel="noopener noreferrer" target="_blank">{{
                t("vocabulary.attribution.entry_link", [
                  text("source", attribution.sourceName),
                  text("form", row.sense.displayForm),
                ])
              }}</a>
              <a :href="attribution.licenceUrl" rel="noopener noreferrer" target="_blank">{{
                t("vocabulary.attribution.licence_link", [
                  text("licence", attribution.licenceId),
                ])
              }}</a>
            </li>
          </ul>
        </li>
      </ul>
    </template>

    <p class="vocabulary-detail__status" role="status" aria-live="polite">{{ statusText }}</p>
  </section>
</template>

<style scoped>
.vocabulary-detail {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.vocabulary-detail p,
.vocabulary-detail__heading {
  margin-block: 0;
}

.vocabulary-detail__heading {
  font-size: 1.375rem;
}

.vocabulary-detail__entry-status,
.vocabulary-detail__form {
  font-weight: 600;
}

.vocabulary-detail__languages {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
  margin-block: 0;
  padding-inline-start: 0;
  list-style: none;
}

.vocabulary-detail__attribution {
  margin-block: 0;
  padding-inline-start: 1.5rem;
  font-size: 0.875rem;
}

/* WCAG 2.2 AA 2.5.8: each attribution link is at least 24 px tall. */
.vocabulary-detail__attribution a {
  display: inline-block;
  min-block-size: 1.5rem;
  line-height: 1.5rem;
  margin-inline-end: 0.5rem;
  color: oklch(0.38 0.1 260);
}

.vocabulary-detail :focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
