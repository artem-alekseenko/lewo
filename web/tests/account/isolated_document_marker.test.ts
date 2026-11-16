import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import type { AuthSession, SessionState } from "@/app/auth/auth_session";
import AccountGate from "@/features/account/AccountGate.vue";
import { PolicyClient, type PolicyState } from "@/features/account/policy_client";
import { isAccountPolicySyncRequest } from "./policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const TEST_DRAFT_MARKER =
  "Non-production test draft, not an approved production legal text.";

const mounted: VueWrapper[] = [];

function jsonResponse(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

function signedInSession(): AuthSession {
  return {
    subscribe(listener: (value: SessionState) => void) {
      listener({ signedIn: true, emailVerified: true, pendingLink: false });
      return () => {};
    },
    async act() {},
  };
}

function consentState(termsSource: string, privacySource: string): PolicyState {
  return {
    state: "consent_required",
    emailVerified: true,
    documents: [
      {
        purpose: "terms",
        version: "test-draft-terms-1",
        digest: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        locale: "en",
        source: termsSource,
        required: true,
      },
      {
        purpose: "privacy",
        version: "test-draft-privacy-1",
        digest: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
        locale: "en",
        source: privacySource,
        required: true,
      },
    ],
    adultConfirmed: false,
    analytics: false,
    marketing: false,
  };
}

function mountGate(state: PolicyState): VueWrapper {
  const fetchImpl = vi.fn<typeof fetch>(async (input) => {
    if (isAccountPolicySyncRequest(input)) {
      return jsonResponse(state);
    }
    throw new Error("unexpected request");
  });
  const tokens = new FakeAuthTokenProvider({
    kind: "valid",
    token: FAKE_AUTH_TOKEN,
  });
  const wrapper = mount(AccountGate, {
    attachTo: document.body,
    props: {
      session: signedInSession(),
      tokens,
      client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
  });
  mounted.push(wrapper);
  return wrapper;
}

describe("isolated document test-draft marker", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    for (const wrapper of mounted) {
      wrapper.unmount();
    }
    mounted.length = 0;
  });

  it("isolated_document_is_marked_test_draft", async () => {
    vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", "lewo-test");
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "lewo-test");
    const wrapper = mountGate(
      consentState(
        "https://test.lewo.app/legal/terms",
        "https://test.lewo.app/legal/privacy",
      ),
    );
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.findAll("a.account-gate__document-link")).toHaveLength(2);
    });
    const region = wrapper.get(".account-gate__documents");

    const links = region.findAll("a.account-gate__document-link");
    const hrefs = links.map((link) => link.attributes("href"));
    expect(hrefs).toEqual([
      "https://test.lewo.app/legal/terms",
      "https://test.lewo.app/legal/privacy",
    ]);

    for (const link of links) {
      const markerId = link.attributes("aria-describedby");
      expect(markerId).toBeTruthy();
      const marker = region.get(`[id="${markerId}"]`);
      expect(marker.classes()).toContain("account-gate__document-marker");
      expect(marker.text()).toBe(TEST_DRAFT_MARKER);
      expect(marker.isVisible()).toBe(true);
      expect(marker.attributes("aria-hidden")).toBeUndefined();
      const anchor = link.element as HTMLAnchorElement;
      expect(anchor.tabIndex).toBe(0);
      expect(anchor.getAttribute("tabindex")).toBeNull();
      anchor.focus();
      expect(document.activeElement).toBe(anchor);
    }
    expect(region.text()).toContain(TEST_DRAFT_MARKER);
  });

  it("production_document_links_omit_the_test_draft_marker", async () => {
    vi.stubEnv("VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT", "lewo-prod");
    vi.stubEnv("VITE_FIREBASE_PROJECT_ID", "lewo-prod");
    const wrapper = mountGate(
      consentState(
        "https://lewo.app/legal/terms-v1",
        "https://lewo.app/legal/privacy-v1",
      ),
    );
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.findAll("a.account-gate__document-link")).toHaveLength(2);
    });
    const region = wrapper.get(".account-gate__documents");
    expect(region.find(".account-gate__document-marker").exists()).toBe(false);
    expect(region.text().toLowerCase()).not.toContain("non-production test draft");
    for (const link of region.findAll("a.account-gate__document-link")) {
      expect(link.attributes("aria-describedby")).toBeUndefined();
      expect(link.attributes("href")).toMatch(/^https:\/\/lewo\.app\/legal\//);
    }
  });
});
