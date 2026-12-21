/**
 * Vocabulary entry from the application shell (018 T043, research R9, R10).
 *
 * The vocabulary view replaces onboarding only after completed onboarding and
 * only while the vocabulary API is mounted. Onboarding still renders first for
 * incomplete users, and a disabled vocabulary flag leaves onboarding unchanged.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import App from "@/App.vue";
import { SCREEN_RESOLVE_PATH } from "@/features/onboarding/application/resolve_screen";
import {
  LANGUAGE_PROFILE_MUTATIONS_PATH,
  LANGUAGE_PROFILE_PATH,
} from "@/features/onboarding/infrastructure/profile_api";
import { VOCABULARY_LOOKUPS_PATH } from "@/features/vocabulary/infrastructure/vocabulary_api";
import { eligiblePolicyState, isAccountPolicySyncRequest } from "../account/policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): Record<string, unknown> {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8")) as Record<
    string,
    unknown
  >;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

const ACCEPTED = readFixture("mutations/accepted.json");
const PROFILE = ACCEPTED.profile;

function firstSaveDocument(init: RequestInit | undefined): Record<string, unknown> {
  const document = readFixture("screen-document/guided-without-assignment-no-timing-anchor.json");
  delete document.currentProfile;
  const body = init?.body === undefined ? {} : (JSON.parse(String(init.body)) as Record<string, unknown>);
  if (typeof body.operationId === "string") {
    document.operationId = body.operationId;
  }
  return document;
}

type Backend = {
  vocabularyEnabled: boolean;
  profileExists: boolean;
};

function backendFetch(backend: Backend) {
  return vi.fn<typeof fetch>(async (input, init) => {
    if (isAccountPolicySyncRequest(input)) {
      return jsonResponse(eligiblePolicyState());
    }
    const url = input instanceof URL ? input : new URL(String(input));
    if (url.pathname.startsWith("/api/v1/vocabulary/")) {
      if (!backend.vocabularyEnabled) {
        return jsonResponse({ code: "not_found" }, 404);
      }
      return new Response(null, { status: 405 });
    }
    if (url.pathname === LANGUAGE_PROFILE_PATH) {
      return backend.profileExists
        ? jsonResponse(PROFILE)
        : jsonResponse(readFixture("errors/resource-not-found.json"), 404);
    }
    if (url.pathname === SCREEN_RESOLVE_PATH) {
      return jsonResponse(firstSaveDocument(init));
    }
    if (url.pathname === LANGUAGE_PROFILE_MUTATIONS_PATH) {
      backend.profileExists = true;
      return jsonResponse(ACCEPTED);
    }
    return jsonResponse({}, 404);
  });
}

function mountApp(fetchImpl: typeof fetch) {
  const attachTo = document.createElement("div");
  document.body.append(attachTo);
  return mount(App, {
    attachTo,
    props: {
      authTokenProvider: new FakeAuthTokenProvider({ kind: "valid", token: FAKE_AUTH_TOKEN }),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
  });
}

function requestedPaths(fetchImpl: ReturnType<typeof backendFetch>): string[] {
  return fetchImpl.mock.calls.map(([input]) =>
    (input instanceof URL ? input : new URL(String(input))).pathname,
  );
}

describe("vocabulary entry from App.vue (T043)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("shows the vocabulary view for a completed user while the vocabulary API is available", async () => {
    const fetchImpl = backendFetch({ vocabularyEnabled: true, profileExists: true });
    const wrapper = mountApp(fetchImpl);

    await vi.waitFor(() => {
      expect(wrapper.find(".vocabulary-view").exists()).toBe(true);
    });
    expect(wrapper.find(".onboarding-view").exists()).toBe(false);
    const radios = wrapper.findAll<HTMLInputElement>('input[name="vocabulary-lookup-language"]');
    expect(radios.map((radio) => radio.element.value)).toEqual(["en", "es", "de"]);
    expect(radios.find((radio) => radio.element.checked)?.element.value).toBe("es");
    const probe = fetchImpl.mock.calls.find(([input]) =>
      String(input).endsWith(VOCABULARY_LOOKUPS_PATH),
    );
    expect(probe?.[1]?.method).toBe("GET");
    wrapper.unmount();
  });

  it("keeps onboarding when the vocabulary API is not mounted (flag off)", async () => {
    const fetchImpl = backendFetch({ vocabularyEnabled: false, profileExists: true });
    const wrapper = mountApp(fetchImpl);

    await vi.waitFor(() => {
      expect(requestedPaths(fetchImpl)).toContain(VOCABULARY_LOOKUPS_PATH);
    });
    await flushPromises();
    expect(wrapper.find(".onboarding-view").exists()).toBe(true);
    expect(wrapper.find(".vocabulary-view").exists()).toBe(false);
    expect(requestedPaths(fetchImpl)).not.toContain(LANGUAGE_PROFILE_PATH);
    wrapper.unmount();
  });

  it("renders onboarding first for an incomplete user and switches to vocabulary after completion", async () => {
    const fetchImpl = backendFetch({ vocabularyEnabled: true, profileExists: false });
    const wrapper = mountApp(fetchImpl);

    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-view").attributes("data-phase")).toBe("editing");
    });
    await vi.waitFor(() => {
      expect(requestedPaths(fetchImpl)).toContain(LANGUAGE_PROFILE_PATH);
    });
    await flushPromises();
    expect(wrapper.find(".vocabulary-view").exists()).toBe(false);

    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="en"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="es"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-option-id="de"] input').setValue(true);
    await wrapper.get('[data-action-type="confirm_role"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-action-type="advance"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-action-type="submit_language_profile"]').trigger("click");

    await vi.waitFor(() => {
      expect(wrapper.find(".vocabulary-view").exists()).toBe(true);
    });
    expect(wrapper.find(".onboarding-view").exists()).toBe(false);
    wrapper.unmount();
  });
});
