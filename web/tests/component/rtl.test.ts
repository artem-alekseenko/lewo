import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
import LanguageRoleSelector from "@/features/onboarding/interface/components/language_role_selector.vue";
import {
  SCREEN_RESOLVE_PATH,
} from "@/features/onboarding/application/resolve_screen";
import {
  DEFAULT_DOCUMENT_DIRECTION,
  UNDECLARED_DOCUMENT_PRESENTATION,
  canonicalizeDeclaredLanguageTag,
  documentPresentationAttrs,
  logicalTabSequence,
  nextLogicalTabTarget,
  optionBidiAttrs,
  optionsInLogicalReadingOrder,
  readDocumentDirection,
  readDocumentPresentationLocale,
  readOptionReadingIdentity,
  shouldPreventSelectionArrowKey,
  useDocumentPresentation,
} from "@/features/onboarding/interface/rtl";
import { parseScreenDocument } from "@/shared/contracts/validate";
import { computed, defineComponent, nextTick } from "vue";
import { CATALOGUE_OPTION_IDS, withCatalogueLanguages } from "./catalogue_options";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

const APPLICATION_ORIGIN = "https://app.example.test";

const CSS_SOURCE = readFileSync(
  join(
    import.meta.dirname,
    "../../src/features/onboarding/interface/styles/onboarding.css",
  ),
  "utf8",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function parseDocument(relativePath: string): Record<string, unknown> {
  const parsed = parseScreenDocument(readFixture(relativePath));
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error(`expected ${relativePath} to parse`);
  }
  return parsed.value as Record<string, unknown>;
}

function cloneRecord(value: unknown): Record<string, unknown> {
  return JSON.parse(JSON.stringify(value)) as Record<string, unknown>;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function operationIdFromInit(init: RequestInit | undefined): string | undefined {
  if (init === undefined || init.body === undefined) {
    return undefined;
  }
  const parsed = JSON.parse(String(init.body)) as Record<string, unknown>;
  return typeof parsed.operationId === "string" ? parsed.operationId : undefined;
}

function documentForResolve(
  base: Record<string, unknown>,
  init: RequestInit | undefined,
): Record<string, unknown> {
  const clone = cloneRecord(base);
  const operationId = operationIdFromInit(init);
  if (operationId !== undefined) {
    clone.operationId = operationId;
  }
  return clone;
}

function attachHost(html: string): HTMLElement {
  const host = document.createElement("div");
  host.innerHTML = html;
  document.body.append(host);
  return host;
}

function mountView(fetchImpl: typeof fetch) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(OnboardingView, {
    attachTo,
    props: {
      authTokenProvider: new FakeAuthTokenProvider({
        kind: "valid",
        token: FAKE_AUTH_TOKEN,
      }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
  });
}

describe("RTL logical reading and focus (T238, FR-A11Y-008/009)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("declares ScreenDocument locale and direction, failing closed to LTR", () => {
    const arabic = parseDocument("screen-document/rtl-locale.json");
    expect(documentPresentationAttrs(arabic)).toEqual({
      lang: "ar",
      dir: "rtl",
    });
    expect(readDocumentDirection(arabic)).toBe("rtl");

    const hebrew = { locale: "he-IL", direction: "rtl" };
    expect(documentPresentationAttrs(hebrew)).toEqual({
      lang: "he-IL",
      dir: "rtl",
    });
    expect(readDocumentPresentationLocale(hebrew)).toBe("he-IL");
    expect(canonicalizeDeclaredLanguageTag("HE-il")).toBe("he-IL");
    expect(
      documentPresentationAttrs({ locale: "sr-Cyrl", direction: "ltr" }),
    ).toEqual({
      lang: "sr-Cyrl",
      dir: "ltr",
    });
    expect(
      documentPresentationAttrs({ locale: "zh-Hant", direction: "ltr" }),
    ).toEqual({
      lang: "zh-Hant",
      dir: "ltr",
    });
    expect(
      documentPresentationAttrs({ locale: "pt-BR", direction: "ltr" }),
    ).toEqual({
      lang: "pt-BR",
      dir: "ltr",
    });

    expect(documentPresentationAttrs(undefined)).toEqual(
      UNDECLARED_DOCUMENT_PRESENTATION,
    );
    expect(readDocumentDirection({ locale: "ar" })).toBe(
      DEFAULT_DOCUMENT_DIRECTION,
    );
    expect(readDocumentDirection({ direction: "vertical" })).toBe("ltr");
    expect(documentPresentationAttrs({ locale: "ar", direction: "ltr" })).toEqual({
      lang: "ar",
      dir: "ltr",
    });
    expect(
      documentPresentationAttrs({ locale: "not a tag", direction: "rtl" }),
    ).toEqual({
      lang: "en",
      dir: "rtl",
    });
  });

  it("keeps catalog source order and mixed option dir without collapsing script or region", () => {
    const options = [
      { optionId: "en", tag: "en", direction: "ltr" },
      {
        optionId: "sr_cyrl",
        tag: "sr-Cyrl",
        script: "Cyrl",
        direction: "ltr",
      },
      {
        optionId: "sr_latn",
        tag: "sr-Latn",
        script: "Latn",
        direction: "ltr",
      },
      { optionId: "pt_br", tag: "pt-BR", region: "BR", direction: "ltr" },
      { optionId: "pt_pt", tag: "pt-PT", region: "PT", direction: "ltr" },
      { optionId: "ar", tag: "ar", direction: "rtl" },
      { optionId: "he", tag: "he", direction: "rtl" },
    ];
    expect(optionsInLogicalReadingOrder(options, "rtl")).toEqual(options);
    expect(
      options.map((option) => readOptionReadingIdentity(option)),
    ).toEqual([
      { optionId: "en", tag: "en", direction: "ltr" },
      {
        optionId: "sr_cyrl",
        tag: "sr-Cyrl",
        script: "Cyrl",
        direction: "ltr",
      },
      {
        optionId: "sr_latn",
        tag: "sr-Latn",
        script: "Latn",
        direction: "ltr",
      },
      { optionId: "pt_br", tag: "pt-BR", region: "BR", direction: "ltr" },
      { optionId: "pt_pt", tag: "pt-PT", region: "PT", direction: "ltr" },
      { optionId: "ar", tag: "ar", direction: "rtl" },
      { optionId: "he", tag: "he", direction: "rtl" },
    ]);
    expect(optionBidiAttrs("rtl")).toEqual({ dir: "rtl" });
    expect(optionBidiAttrs("ltr")).toEqual({ dir: "ltr" });
    expect(optionBidiAttrs("auto")).toEqual({ dir: "ltr" });
  });

  it("keeps Tab and selection in DOM reading order under dir=rtl", () => {
    const host = attachHost(`
      <div dir="rtl">
        <h2 tabindex="-1">أدوار اللغة</h2>
        <input type="radio" name="native" value="en">
        <input type="radio" name="native" value="ar">
        <button type="button">متابعة</button>
      </div>
    `);
    const sequence = logicalTabSequence(host, "rtl");
    expect(sequence.map((node) => node.tagName)).toEqual([
      "INPUT",
      "INPUT",
      "BUTTON",
    ]);
    expect(nextLogicalTabTarget(host, sequence[0] ?? null, false, "rtl")).toBe(
      sequence[1],
    );
    expect(nextLogicalTabTarget(host, sequence[2] ?? null, false, "rtl")).toBeNull();
    expect(nextLogicalTabTarget(host, sequence[0] ?? null, true, "rtl")).toBeNull();
    expect(
      shouldPreventSelectionArrowKey(
        new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }),
      ),
    ).toBe(false);
    host.remove();
  });

  it("coordinates with onboarding.css logical properties rather than physical left/right", () => {
    expect(CSS_SOURCE).toMatch(/\.onboarding-view\[dir="rtl"\]/);
    expect(CSS_SOURCE).toMatch(/unicode-bidi:\s*isolate/);
    expect(CSS_SOURCE).toMatch(/text-align:\s*start/);
    expect(CSS_SOURCE).toMatch(/padding-inline/);
    expect(CSS_SOURCE).toMatch(/margin-inline/);
    expect(CSS_SOURCE).not.toMatch(/padding-left|padding-right|margin-left|margin-right/);
    expect(CSS_SOURCE).not.toMatch(/text-align:\s*(left|right)/);
  });

  it("exposes declared lang and dir from the composable", async () => {
    const Probe = defineComponent({
      setup() {
        const source = computed(() => ({ locale: "he-IL", direction: "rtl" }));
        const presentation = useDocumentPresentation(source);
        return { presentation };
      },
      template: `<div :lang="presentation.lang" :dir="presentation.dir"></div>`,
    });
    const wrapper = mount(Probe);
    await nextTick();
    expect(wrapper.get("div").attributes("lang")).toBe("he-IL");
    expect(wrapper.get("div").attributes("dir")).toBe("rtl");
    wrapper.unmount();
  });

  it("renders Arabic and Hebrew documents with logical host attrs and mixed option dir", async () => {
    const arabicDocument = cloneRecord(
      readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
    );
    delete arabicDocument.currentProfile;
    arabicDocument.locale = "ar";
    arabicDocument.direction = "rtl";
    const hebrewDocument = cloneRecord(arabicDocument);
    hebrewDocument.locale = "he-IL";

    async function renderLocale(document: Record<string, unknown>) {
      const fetchImpl = vi.fn<typeof fetch>(async (input, init) => {
        const url = input instanceof URL ? input : new URL(String(input));
        if (url.pathname === SCREEN_RESOLVE_PATH) {
          return jsonResponse(documentForResolve(document, init));
        }
        return jsonResponse({ ok: true });
      });
      const wrapper = mountView(fetchImpl);
      await vi.waitFor(() => {
        expect(wrapper.get(".onboarding-view").attributes("data-phase")).toBe(
          "editing",
        );
      });
      await flushPromises();
      return wrapper;
    }

    const arabic = await renderLocale(arabicDocument);
    expect(arabic.get(".onboarding-view").attributes("lang")).toBe("ar");
    expect(arabic.get(".onboarding-view").attributes("dir")).toBe("rtl");
    expect(arabic.get(".role-explanation__heading").text()).toBe("أدوار اللغة");
    const arabicHost = arabic.get(".onboarding-view").element;
    expect(arabicHost).toBeInstanceOf(HTMLElement);
    if (arabicHost instanceof HTMLElement) {
      const sequence = logicalTabSequence(arabicHost, "rtl");
      expect(sequence.length).toBeGreaterThan(0);
      expect(nextLogicalTabTarget(arabicHost, sequence[0] ?? null, false, "rtl")).toBe(
        sequence[1] ?? null,
      );
    }
    arabic.unmount();

    const hebrew = await renderLocale(hebrewDocument);
    expect(hebrew.get(".onboarding-view").attributes("lang")).toBe("he-IL");
    expect(hebrew.get(".onboarding-view").attributes("dir")).toBe("rtl");
    expect(hebrew.get(".role-explanation__heading").text()).toBe("תפקידי שפה");
    hebrew.unmount();
  });

  it("isolates opposite-direction option labels inside an RTL host", () => {
    const document = parseDocument("screen-document/rtl-locale.json");
    const sections = document.requiredSections as Record<string, unknown>[];
    const native = sections.find(
      (section) => section.sectionType === "native_language_selection",
    );
    expect(native).toBeDefined();
    // No catalogue option is right-to-left, so the fixture's own Arabic option
    // follows the catalogue options; the catalogs hold no name for it.
    const fixtureCatalog = document.catalog as Record<string, unknown>;
    const rtlOption = (fixtureCatalog.languages as Record<string, unknown>[]).find(
      (option) => option.optionId === "ar",
    );
    expect(rtlOption).toBeDefined();
    const catalogueCatalog = withCatalogueLanguages(fixtureCatalog);
    const catalog = {
      ...catalogueCatalog,
      languages: [...(catalogueCatalog.languages as unknown[]), rtlOption],
    };
    const wrapper = mount(LanguageRoleSelector, {
      props: {
        component: (native as Record<string, unknown>).primary,
        catalog,
        locale: "ar",
      },
    });
    expect(wrapper.get('[data-option-id="ar"]').attributes("dir")).toBe("rtl");
    expect(wrapper.get('[data-option-id="en"]').attributes("dir")).toBe("ltr");
    expect(wrapper.get('[data-option-id="sr-Latn"]').attributes("dir")).toBe("ltr");
    const optionIds = wrapper
      .findAll("[data-option-id]")
      .map((node) => node.attributes("data-option-id"));
    expect(optionIds).toEqual([...CATALOGUE_OPTION_IDS, "ar"]);
    const optionName = (optionId: string) =>
      wrapper
        .get(`[data-option-id="${optionId}"]`)
        .get(".language-role-selector__option-name")
        .text();
    expect(optionName("en")).toBe("الإنجليزية");
    expect(optionName("sr-Latn")).toBe("الصربية (اللاتينية)");
  });
});
