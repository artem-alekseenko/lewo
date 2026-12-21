<script lang="ts" setup>
/**
 * "About the data" (T063, FR-020, AC-US6-001).
 *
 * Lists exactly the sources the server returns, in its order. Each source shows
 * its name, active version with date, licence link and change notice. The list
 * is loaded each time the panel opens, so reopening it retries a failed load.
 */
import { onMounted, ref, shallowRef } from "vue";
import {
  formatMessage,
  resolvePresentationLocale,
  type MessageArgument,
} from "@/shared/i18n";
import type { SourceSummary } from "../domain/vocabulary_contract";
import type { VocabularyApiClient } from "../infrastructure/vocabulary_api";

const props = defineProps<{
  locale?: string;
  client: Pick<VocabularyApiClient, "listDataSources">;
}>();

const sources = shallowRef<readonly SourceSummary[]>([]);
const statusText = ref("");

function t(messageId: string, args: readonly MessageArgument[] = []): string {
  return formatMessage(messageId, { locale: props.locale, arguments: args });
}

/** The label names the imported dump; the date is when it became active. */
function activeVersion(source: SourceSummary): string {
  const date = new Intl.DateTimeFormat(resolvePresentationLocale(props.locale), {
    dateStyle: "medium",
  }).format(new Date(source.activatedAt));
  return t("vocabulary.about.active_version", [
    { kind: "text", name: "version", value: source.activeVersionLabel },
    { kind: "text", name: "date", value: date },
  ]);
}

onMounted(async () => {
  const response = await props.client.listDataSources().catch(() => undefined);
  if (response?.ok) {
    sources.value = response.sources;
    return;
  }
  const code = response?.error?.code;
  statusText.value =
    (code === undefined ? "" : t(`error.${code}`)) || t("error.temporarily_unavailable");
});
</script>

<template>
  <section class="vocabulary-about" aria-labelledby="vocabulary-about-heading">
    <h2 id="vocabulary-about-heading">{{ t("vocabulary.about.heading") }}</h2>
    <template v-if="sources.length > 0">
      <p>{{ t("vocabulary.about.intro") }}</p>
      <ul class="vocabulary-about__sources">
        <li v-for="source in sources" :key="source.sourceId" :data-source-id="source.sourceId">
          <dl>
            <dt>{{ t("vocabulary.about.source_name") }}</dt>
            <dd dir="auto">{{ source.sourceName }}</dd>
            <dt>{{ t("vocabulary.about.version_date") }}</dt>
            <dd>
              <time :datetime="source.activatedAt">{{ activeVersion(source) }}</time>
            </dd>
            <dt>{{ t("vocabulary.about.licence") }}</dt>
            <dd>
              <a :href="source.licenceUrl" rel="noopener noreferrer" target="_blank">{{
                source.licenceId
              }}</a>
            </dd>
            <dt>{{ t("vocabulary.about.change_notice") }}</dt>
            <dd dir="auto">{{ source.changeNotice }}</dd>
          </dl>
        </li>
      </ul>
    </template>
    <p class="vocabulary-about__status" role="status" aria-live="polite">{{ statusText }}</p>
  </section>
</template>

<style scoped>
.vocabulary-about {
  max-inline-size: 40rem;
  color: oklch(0.25 0.03 260);
}

.vocabulary-about__sources {
  display: flex;
  flex-direction: column;
  gap: 1rem;
  padding-inline-start: 0;
  list-style: none;
}

.vocabulary-about dl {
  display: grid;
  grid-template-columns: max-content 1fr;
  gap: 0.25rem 1rem;
  margin-block: 0;
}

.vocabulary-about dt {
  font-weight: 600;
}

.vocabulary-about dd {
  margin-inline-start: 0;
}

/* WCAG 2.2 AA 2.5.8: the link is at least 24 px tall. */
.vocabulary-about a {
  display: inline-block;
  min-block-size: 1.5rem;
  line-height: 1.5rem;
  color: oklch(0.38 0.1 260);
}

.vocabulary-about :focus-visible {
  outline: 0.125rem solid oklch(0.45 0.12 260);
  outline-offset: 0.125rem;
}
</style>
