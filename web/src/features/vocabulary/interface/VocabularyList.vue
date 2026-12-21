<script lang="ts" setup>
/**
 * The user's saved entries, newest first (T056, FR-024, US3).
 *
 * - Pages of at most 50 entries follow the server cursor. An entry that is
 *   already shown is never added twice.
 * - Deleting asks for confirmation inline. All steps are plain buttons, and
 *   focus follows the question and its answer.
 * - A deletion goes through the account's offline queue. Until the server has
 *   accepted it, the entry stays in the list marked as being deleted.
 * - Words whose save is still queued are listed as being saved. The list replays
 *   the queue when it opens and after each backoff, whatever the queue holds.
 * - Saves, confirmations and deletions settled anywhere on the screen update
 *   the loaded entries.
 * - Attribution links sit next to every piece of dictionary text (FR-020).
 */
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import {
  formatMessage,
  resolvePresentationLocale,
  type MessageArgument,
} from "@/shared/i18n";
import {
  retryBackoffMs,
  type QueuedOperation,
  type QueuedSave,
  type SaveEntryOutcome,
  type SaveEntryService,
} from "../application/save_entry";
import type {
  EntryId,
  LanguageTag,
  SenseView,
  VocabularyEntry,
} from "../domain/vocabulary_contract";
import type {
  VocabularyApiClient,
  VocabularyApiFailure,
} from "../infrastructure/vocabulary_api";
import type { LookupLanguage } from "./LookupView.vue";

const props = defineProps<{
  /** The user's LanguageSet in display order. */
  languages: readonly LookupLanguage[];
  learningLanguage: LanguageTag;
  locale?: string;
  client: Pick<VocabularyApiClient, "listVocabularyEntries">;
  saveService: Pick<SaveEntryService, "delete" | "replay" | "pending" | "subscribe">;
}>();

const emit = defineEmits<{
  open: [entryId: EntryId];
  /** The user confirmed the deletion; it may still be queued. */
  delete: [entryId: EntryId];
}>();

const idPrefix = "vocabulary-list";

const root = ref<HTMLElement | null>(null);
const heading = ref<HTMLElement | null>(null);
const entries = shallowRef<readonly VocabularyEntry[]>([]);
const nextCursor = ref<string | undefined>(undefined);
const loadState = ref<"loading" | "loaded" | "failed">("loading");
const deletingIds = shallowRef<ReadonlySet<EntryId>>(new Set());
/** Queued saves, in the order the user made them. */
const savingForms = shallowRef<readonly QueuedSave[]>([]);
const confirmingId = ref<EntryId | undefined>(undefined);
const statusText = ref("");
/** Keeps a page that was requested before a deletion from restoring the entry. */
const deletedIds = new Set<EntryId>();
let mounted = true;
let retryTimer: ReturnType<typeof setTimeout> | undefined;
let unsubscribe: (() => void) | undefined;

function t(messageId: string, args: readonly MessageArgument[] = []): string {
  return formatMessage(messageId, { locale: props.locale, arguments: args });
}

function text(name: string, value: string): MessageArgument {
  return { kind: "text", name, value };
}

function failureText(failure: VocabularyApiFailure | undefined): string {
  const code = failure?.error?.code;
  return (code === undefined ? "" : t(`error.${code}`)) || t("error.temporarily_unavailable");
}

function languageName(tag: LanguageTag): string {
  return props.languages.find((item) => item.tag === tag)?.name ?? tag;
}

/** An entry may keep a language that has left the user's set. */
function direction(tag: LanguageTag): "ltr" | "rtl" | "auto" {
  return props.languages.find((item) => item.tag === tag)?.direction ?? "auto";
}

/** The learning-language sense first, then the translations in set order. */
function senses(entry: VocabularyEntry): readonly SenseView[] {
  const order = [
    props.learningLanguage,
    entry.typedLanguage,
    ...props.languages.map((item) => item.tag),
    ...Object.keys(entry.selections),
  ];
  return [...new Set(order)].flatMap((tag) => entry.selections[tag] ?? []);
}

function title(entry: VocabularyEntry): MessageArgument {
  return text("form", senses(entry)[0]?.displayForm ?? "");
}

function missingNames(entry: VocabularyEntry): string {
  return new Intl.ListFormat(resolvePresentationLocale(props.locale)).format(
    entry.missingLanguages.map(languageName),
  );
}

function addedOn(entry: VocabularyEntry): string {
  const date = new Intl.DateTimeFormat(resolvePresentationLocale(props.locale), {
    dateStyle: "medium",
  }).format(new Date(entry.createdAt));
  return t("vocabulary.list.added", [text("date", date)]);
}

/** Newest first by server time; the sort is stable, so page order breaks ties. */
function show(next: readonly VocabularyEntry[]): void {
  entries.value = [...next].sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt));
}

function isShown(entryId: EntryId): boolean {
  return entries.value.some((entry) => entry.entryId === entryId);
}

/** Load the first page, or the page after the last loaded one. */
async function loadPage(): Promise<readonly VocabularyEntry[]> {
  loadState.value = "loading";
  const response = await props.client
    .listVocabularyEntries(nextCursor.value)
    .catch(() => undefined);
  if (!mounted) {
    return [];
  }
  if (!response?.ok) {
    if (response?.error?.code === "invalid_cursor") {
      // Page again from the start; entries already shown are skipped.
      nextCursor.value = undefined;
    }
    loadState.value = "failed";
    statusText.value = failureText(response);
    return [];
  }
  const added = response.page.entries.filter(
    (entry) => !isShown(entry.entryId) && !deletedIds.has(entry.entryId),
  );
  show([...entries.value, ...added]);
  nextCursor.value = response.page.nextCursor;
  loadState.value = "loaded";
  return added;
}

async function onMore(): Promise<void> {
  if (loadState.value === "loading") {
    return;
  }
  const added = await loadPage();
  if (!mounted || loadState.value === "failed") {
    return;
  }
  statusText.value = t("vocabulary.list.count", [
    { kind: "integer", name: "n", value: entries.value.length },
  ]);
  await nextTick();
  // The last page removes the focused button; continue at the first new entry.
  if (document.activeElement === document.body) {
    focusIn(added[0]?.entryId, "open");
  }
}

/** Focus one control of an entry, or the list heading when it is gone. */
function focusIn(entryId: EntryId | undefined, control: "open" | "delete" | "question"): void {
  const target = root.value?.querySelector<HTMLElement>(`#${idPrefix}-${control}-${entryId}`);
  (target ?? heading.value)?.focus();
}

/** Show queued saves and deletions and schedule the next replay. */
async function readQueue(): Promise<void> {
  const operations: readonly QueuedOperation[] = await props.saveService
    .pending()
    .catch(() => []);
  if (!mounted) {
    return;
  }
  deletingIds.value = new Set(
    operations.flatMap((op) => (op.kind === "delete" ? op.entryId : [])),
  );
  savingForms.value = operations.filter((op): op is QueuedSave => op.kind === "save");
  clearTimeout(retryTimer);
  const head = operations[0];
  if (head !== undefined) {
    // The queue replays in creation order, so its head decides the backoff.
    retryTimer = setTimeout(() => void replayQueued(), retryBackoffMs(head.attempts));
  }
}

async function replayQueued(): Promise<void> {
  const outcomes = await props.saveService.replay().catch(() => []);
  await readQueue();
  if (!mounted) {
    return;
  }
  // The user made these saves earlier, so no other component announces them.
  for (const outcome of outcomes) {
    if (outcome.kind === "saved") {
      statusText.value = t("vocabulary.meanings.saved");
    } else if (outcome.kind === "return_to_lookup") {
      statusText.value = t(outcome.messageId);
    } else if (outcome.kind === "expired") {
      statusText.value = t("error.operation_expired");
    } else if (outcome.kind === "failed") {
      statusText.value = failureText(outcome.failure);
    }
  }
}

/** Outcomes of every queued operation, whichever component replayed it. */
function onOutcome(outcome: SaveEntryOutcome): void {
  void readQueue();
  switch (outcome.kind) {
    case "saved":
    case "confirmed": {
      const { entry } = outcome;
      show([...entries.value.filter((item) => item.entryId !== entry.entryId), entry]);
      return;
    }
    case "deleted":
      deletedIds.add(outcome.entryId);
      entries.value = entries.value.filter((entry) => entry.entryId !== outcome.entryId);
      statusText.value = t("vocabulary.list.deleted");
      return;
    case "delete_failed":
      statusText.value =
        outcome.failure === undefined
          ? t("vocabulary.list.delete_expired")
          : failureText(outcome.failure);
      return;
  }
}

async function askDelete(entryId: EntryId): Promise<void> {
  confirmingId.value = entryId;
  await nextTick();
  focusIn(entryId, "question");
}

async function cancelDelete(entryId: EntryId): Promise<void> {
  confirmingId.value = undefined;
  await nextTick();
  focusIn(entryId, "delete");
}

async function confirmDelete(entryId: EntryId): Promise<void> {
  confirmingId.value = undefined;
  deletingIds.value = new Set([...deletingIds.value, entryId]);
  statusText.value = t("vocabulary.list.deleting");
  heading.value?.focus();
  emit("delete", entryId);
  try {
    await props.saveService.delete(entryId);
  } catch {
    statusText.value = t("error.temporarily_unavailable");
  }
  await readQueue();
}

onMounted(async () => {
  unsubscribe = props.saveService.subscribe(onOutcome);
  await Promise.all([loadPage(), readQueue()]);
  if (mounted && retryTimer !== undefined) {
    await replayQueued();
  }
});

onBeforeUnmount(() => {
  mounted = false;
  unsubscribe?.();
  clearTimeout(retryTimer);
});
</script>

<template>
  <section ref="root" class="vocabulary-list" :aria-labelledby="`${idPrefix}-heading`">
    <h2 :id="`${idPrefix}-heading`" ref="heading" class="vocabulary-list__heading" tabindex="-1">
      {{ t("vocabulary.list.heading") }}
    </h2>

    <p
      v-if="loadState === 'loaded' && entries.length === 0 && savingForms.length === 0 && nextCursor === undefined"
      class="vocabulary-list__empty"
    >
      {{ t("vocabulary.list.empty") }}
    </p>

    <ul v-if="savingForms.length > 0" class="vocabulary-list__entries">
      <li v-for="op in savingForms" :key="op.operationId" class="vocabulary-list__saving">
        <span
          class="vocabulary-list__form"
          :lang="op.request.typedLanguage"
          :dir="direction(op.request.typedLanguage)"
        >{{ op.form }}</span>
        {{ t("vocabulary.meanings.saving") }}
      </li>
    </ul>

    <ul v-if="entries.length > 0" class="vocabulary-list__entries">
      <li
        v-for="entry in entries"
        :key="entry.entryId"
        class="vocabulary-list__entry"
        :data-entry-id="entry.entryId"
      >
        <ul class="vocabulary-list__senses">
          <li v-for="sense in senses(entry)" :key="sense.language" :data-language="sense.language">
            <span
              class="vocabulary-list__form"
              :lang="sense.language"
              :dir="direction(sense.language)"
            >{{ sense.displayForm }}</span>
            <template v-for="attribution in sense.attribution" :key="attribution.sourceId">
              <a :href="attribution.entryUrl" rel="noopener noreferrer" target="_blank">{{
                t("vocabulary.attribution.entry_link", [
                  text("source", attribution.sourceName),
                  text("form", sense.displayForm),
                ])
              }}</a>
              <a :href="attribution.licenceUrl" rel="noopener noreferrer" target="_blank">{{
                t("vocabulary.attribution.licence_link", [text("licence", attribution.licenceId)])
              }}</a>
            </template>
          </li>
        </ul>

        <p>
          {{ t(`vocabulary.meanings.status_${entry.status}`) }}
          <time :datetime="entry.createdAt">{{ addedOn(entry) }}</time>
        </p>
        <p v-if="entry.missingLanguages.length > 0" class="vocabulary-list__missing">
          {{ t("vocabulary.missing.heading") }}: {{ missingNames(entry) }}
        </p>

        <p v-if="deletingIds.has(entry.entryId)" class="vocabulary-list__deleting">
          {{ t("vocabulary.list.deleting") }}
        </p>
        <div
          v-else-if="confirmingId === entry.entryId"
          :id="`${idPrefix}-question-${entry.entryId}`"
          class="vocabulary-list__actions"
          role="group"
          tabindex="-1"
          :aria-label="t('vocabulary.list.confirm_question', [title(entry)])"
          @keydown.esc="cancelDelete(entry.entryId)"
        >
          <span>{{ t("vocabulary.list.confirm_question", [title(entry)]) }}</span>
          <button
            type="button"
            class="vocabulary-list__confirm"
            @click="confirmDelete(entry.entryId)"
          >
            {{ t("vocabulary.list.confirm") }}
          </button>
          <button type="button" class="vocabulary-list__cancel" @click="cancelDelete(entry.entryId)">
            {{ t("vocabulary.list.cancel") }}
          </button>
        </div>
        <div v-else class="vocabulary-list__actions">
          <button
            :id="`${idPrefix}-open-${entry.entryId}`"
            type="button"
            class="vocabulary-list__open"
            @click="emit('open', entry.entryId)"
          >
            {{ t("vocabulary.list.open", [title(entry)]) }}
          </button>
          <button
            :id="`${idPrefix}-delete-${entry.entryId}`"
            type="button"
            class="vocabulary-list__delete"
            @click="askDelete(entry.entryId)"
          >
            {{ t("vocabulary.list.delete", [title(entry)]) }}
          </button>
        </div>
      </li>
    </ul>

    <button
      v-if="loadState === 'failed' || nextCursor !== undefined"
      type="button"
      class="vocabulary-list__more"
      @click="onMore"
    >
      {{ t(loadState === "failed" ? "vocabulary.list.retry" : "vocabulary.list.more") }}
    </button>

    <p class="vocabulary-list__status" role="status" aria-live="polite">{{ statusText }}</p>
  </section>
</template>

<style scoped>
.vocabulary-list {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.vocabulary-list p,
.vocabulary-list__heading {
  margin-block: 0;
}

.vocabulary-list__heading {
  font-size: 1.375rem;
}

.vocabulary-list__entries,
.vocabulary-list__senses {
  display: flex;
  flex-direction: column;
  gap: 0.25rem;
  margin-block: 0;
  padding-inline-start: 0;
  list-style: none;
}

.vocabulary-list__entries {
  gap: 1rem;
}

.vocabulary-list__entry {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
}

.vocabulary-list__form {
  margin-inline-end: 0.5rem;
  font-weight: 600;
}

/* WCAG 2.2 AA 2.5.8: each link and button is at least 24 px tall. */
.vocabulary-list__senses a {
  display: inline-block;
  min-block-size: 1.5rem;
  line-height: 1.5rem;
  margin-inline-end: 0.5rem;
  font-size: 0.875rem;
  color: oklch(0.38 0.1 260);
}

.vocabulary-list button {
  min-block-size: 1.5rem;
}

.vocabulary-list__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 0.5rem;
  align-items: center;
}

.vocabulary-list :focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
