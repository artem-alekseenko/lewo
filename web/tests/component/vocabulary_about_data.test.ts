/**
 * "About the data" from the vocabulary view (018 T063, FR-020, AC-US6-001).
 *
 * The view runs with the real API client; only HTTP is a test double. The
 * response is the shared contract fixture.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import axe from "axe-core";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import { openVocabularyAccountSession } from "@/features/vocabulary/application/account_session";
import { vocabularyHomeFromProfile } from "@/features/vocabulary/application/vocabulary_home";
import type { DataSourceList } from "@/features/vocabulary/domain/vocabulary_contract";
import { VOCABULARY_DATA_SOURCES_PATH } from "@/features/vocabulary/infrastructure/vocabulary_api";
import VocabularyView from "@/features/vocabulary/interface/VocabularyView.vue";
import { ACCOUNT_BINDING_ID, DOG_PROFILE } from "../e2e/vocabulary-fixtures";

const SOURCE_LIST = JSON.parse(
  readFileSync(
    join(
      import.meta.dirname,
      "../../../specs/018-vocabulary-core/contracts/fixtures/v1/sources/list.json",
    ),
    "utf8",
  ),
) as DataSourceList;

function json(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

async function openView(dataSources: () => Response) {
  const fetchImpl = vi.fn<typeof fetch>(async (input) =>
    new URL(String(input)).pathname === VOCABULARY_DATA_SOURCES_PATH
      ? dataSources()
      : json({ entries: [] }),
  );
  const session = openVocabularyAccountSession({
    tokens: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
    fetch: fetchImpl,
    origin: "https://app.example.test",
    persistence: {
      read: async () => undefined,
      update: async () => undefined,
      delete: async () => undefined,
    },
  });
  const wrapper = mount(VocabularyView, {
    attachTo: document.body.appendChild(document.createElement("main")),
    props: {
      home: vocabularyHomeFromProfile(DOG_PROFILE, "en")!,
      client: session.client,
      saveService: session.createSaveService(ACCOUNT_BINDING_ID),
      locale: "en",
    },
  });
  await flushPromises();
  const toggle = async () => {
    await wrapper.get(".vocabulary-view__about").trigger("click");
    await flushPromises();
  };
  return { wrapper, toggle };
}

describe("About the data (T063)", () => {
  afterEach(() => {
    document.body.replaceChildren();
  });

  it("lists exactly the returned sources with version, licence link and change notice (AC-US6-001)", async () => {
    const { wrapper, toggle } = await openView(() => json(SOURCE_LIST));
    const button = wrapper.get(".vocabulary-view__about");
    expect(button.text()).toBe("About the data");
    expect(button.attributes("aria-expanded")).toBe("false");
    expect(wrapper.find(".vocabulary-about").exists()).toBe(false);

    await toggle();

    expect(button.attributes("aria-expanded")).toBe("true");
    const dates = new Intl.DateTimeFormat("en", { dateStyle: "medium" });
    const shown = wrapper.findAll(".vocabulary-about [data-source-id]").map((item) => ({
      sourceId: item.attributes("data-source-id"),
      values: item.findAll("dd").map((value) => value.text()),
      activatedAt: item.get("time").attributes("datetime"),
      licenceUrl: item.get("a").attributes("href"),
    }));
    expect(shown).toEqual(
      SOURCE_LIST.sources.map((source) => ({
        sourceId: source.sourceId,
        values: [
          source.sourceName,
          `${source.activeVersionLabel}, active since ${dates.format(new Date(source.activatedAt))}`,
          source.licenceId,
          source.changeNotice,
        ],
        activatedAt: source.activatedAt,
        licenceUrl: source.licenceUrl,
      })),
    );
    const { violations } = await axe.run(wrapper.get(".vocabulary-about").element, {
      rules: { "color-contrast": { enabled: false }, "target-size": { enabled: false } },
    });
    expect(violations.map((violation) => violation.id)).toEqual([]);

    await toggle();
    expect(wrapper.find(".vocabulary-about").exists()).toBe(false);
    wrapper.unmount();
  });

  it("reports a response that breaks the contract and loads again when reopened", async () => {
    let body: unknown = { sources: [{ sourceId: "wiktionary-he" }] };
    const { wrapper, toggle } = await openView(() => json(body));

    await toggle();
    expect(wrapper.findAll("[data-source-id]")).toHaveLength(0);
    expect(wrapper.get(".vocabulary-about__status").text()).toBe(
      "Vocabulary is unavailable. Try again later.",
    );

    body = SOURCE_LIST;
    await toggle();
    await toggle();
    expect(wrapper.findAll("[data-source-id]")).toHaveLength(SOURCE_LIST.sources.length);
    expect(wrapper.get(".vocabulary-about__status").text()).toBe("");
    wrapper.unmount();
  });
});
