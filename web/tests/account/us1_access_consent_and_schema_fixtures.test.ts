import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  FAKE_AUTH_TOKEN,
  FakeAuthTokenProvider,
} from "@/app/auth/fake_auth_token_provider";
import type { AuthSession, SessionState } from "@/app/auth/auth_session";
import AccountGate from "@/features/account/AccountGate.vue";
import {
  ACCOUNT_POLICY_ACCEPT_PATH,
  ACCOUNT_POLICY_CHOICES_PATH,
  ACCOUNT_POLICY_WITHDRAW_PATH,
  PolicyClient,
  PolicyClientError,
  parsePolicy,
} from "@/features/account/policy_client";
import {
  eligiblePolicyState,
  isAccountPolicySyncRequest,
  readPolicyFixture,
  requestPathname,
} from "./policy_test_support";

const APPLICATION_ORIGIN = "https://app.example.test";
const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/004-registration-account-policy/contracts/fixtures/v1",
);

type FixtureEntry = {
  path: string;
  expected: "valid" | "invalid";
  rejectionLayer: "schema" | "application" | null;
  errorOrInvariantId: string | null;
};

type FixtureManifest = {
  fixtures: FixtureEntry[];
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

function fakeSession(signedIn = true): AuthSession {
  const listeners = new Set<(state: SessionState) => void>();
  return {
    subscribe(listener) {
      listeners.add(listener);
      listener({ signedIn, emailVerified: false, pendingLink: false });
      return () => {
        listeners.delete(listener);
      };
    },
    async act() {},
  };
}

function mountGate(fetchImpl: typeof fetch, tokens = new FakeAuthTokenProvider({
  kind: "valid",
  token: FAKE_AUTH_TOKEN,
})) {
  return mount(AccountGate, {
    props: {
      session: fakeSession(true),
      tokens,
      client: new PolicyClient(tokens, fetchImpl, APPLICATION_ORIGIN),
      fetch: fetchImpl,
      origin: APPLICATION_ORIGIN,
    },
    slots: {
      default: `<div class="onboarding-probe" data-onboarding="mounted" />`,
    },
  });
}

function readManifest(): FixtureManifest {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, "manifest.json"), "utf8")) as FixtureManifest;
}

describe("US1 policy schema fixtures (FR-010, FR-012)", () => {
  it("accepts every valid policy-state fixture and never treats unverified or empty registry as eligible", () => {
    const manifest = readManifest();
    const stateEntries = manifest.fixtures.filter((entry) => entry.path.startsWith("states/"));
    expect(stateEntries.length).toBeGreaterThan(0);

    for (const entry of stateEntries) {
      const fixture = readPolicyFixture(entry.path);
      if (entry.expected === "valid") {
        const parsed = parsePolicy(fixture);
        expect(parsed.state).toBe(
          (fixture as { state: string }).state,
        );
        if (parsed.state === "eligible") {
          expect(parsed.emailVerified).toBe(true);
          expect(parsed.adultConfirmed).toBe(true);
          expect(parsed.documents).toHaveLength(2);
        }
        if (entry.path.endsWith("consent-required-unverified.json")) {
          expect(parsed.emailVerified).toBe(false);
          expect(parsed.state).toBe("consent_required");
        }
        if (entry.path.endsWith("policy-unavailable.json")) {
          expect(parsed.state).toBe("policy_unavailable");
          expect(parsed.documents).toHaveLength(0);
        }
      } else {
        expect(() => parsePolicy(fixture)).toThrow(PolicyClientError);
        if (entry.errorOrInvariantId === "FR-012.empty-registry-fail-closed") {
          const emptyEligible = fixture as {
            state: string;
            documents: unknown[];
            emailVerified: boolean;
          };
          expect(emptyEligible.state).toBe("eligible");
          expect(emptyEligible.documents).toHaveLength(0);
          expect(emptyEligible.emailVerified).toBe(true);
        }
      }
    }
  });

  it("rejects schema-negative identity fields so they cannot supply authority", () => {
    const manifest = readManifest();
    const identityNegatives = manifest.fixtures.filter(
      (entry) =>
        entry.expected === "invalid" &&
        entry.rejectionLayer === "schema" &&
        (entry.errorOrInvariantId?.includes("identity") ||
          entry.errorOrInvariantId?.includes("FR-010")),
    );
    expect(identityNegatives.length).toBeGreaterThan(0);
    for (const entry of identityNegatives) {
      if (!entry.path.startsWith("states/")) {
        continue;
      }
      expect(() => parsePolicy(readPolicyFixture(entry.path))).toThrow(
        PolicyClientError,
      );
    }
  });
});

describe("US1 policy client token and evidence matrix (SC-001; FR-002..004)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("fails closed on a bare/absent token and never calls policy transport", async () => {
    const fetchImpl = vi.fn<typeof fetch>();
    const client = new PolicyClient(
      new FakeAuthTokenProvider({ kind: "absent" }),
      fetchImpl,
      APPLICATION_ORIGIN,
    );
    await expect(client.request("sync")).rejects.toBeInstanceOf(PolicyClientError);
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("fails closed on an invalid token without admitting the caller", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse(eligiblePolicyState()));
    const client = new PolicyClient(
      new FakeAuthTokenProvider({ kind: "invalid" }),
      fetchImpl,
      APPLICATION_ORIGIN,
    );
    await expect(client.request("sync")).rejects.toBeInstanceOf(PolicyClientError);
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("parses verified exact current evidence as eligible and unverified as consent_required", () => {
    const verified = parsePolicy(eligiblePolicyState());
    expect(verified.state).toBe("eligible");
    expect(verified.emailVerified).toBe(true);
    expect(verified.documents.map((document) => document.version).sort()).toEqual([
      "test-privacy-1",
      "test-terms-1",
    ]);

    const unverified = parsePolicy(
      readPolicyFixture("states/consent-required-unverified.json"),
    );
    expect(unverified.state).toBe("consent_required");
    expect(unverified.emailVerified).toBe(false);
  });

  it("POSTs exact current accept documents and fails closed on outdated versions", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>();
    const client = new PolicyClient(provider, fetchImpl, APPLICATION_ORIGIN);
    const current = eligiblePolicyState() as {
      documents: Array<{ purpose: string; version: string; digest: string }>;
    };

    fetchImpl.mockResolvedValueOnce(jsonResponse(eligiblePolicyState()));
    await expect(
      client.request("accept", {
        operationId: "00000000-0000-4000-8000-000000000001",
        documents: current.documents.map(({ purpose, version, digest }) => ({
          purpose,
          version,
          digest,
        })),
        adultConfirmed: true,
      }),
    ).resolves.toMatchObject({ state: "eligible" });
    expect(requestPathname(fetchImpl.mock.calls[0]?.[0] ?? "")).toBe(
      ACCOUNT_POLICY_ACCEPT_PATH,
    );

    fetchImpl.mockResolvedValueOnce(
      jsonResponse({ code: "operation_conflict" }, 409),
    );
    await expect(
      client.request("accept", {
        operationId: "00000000-0000-4000-8000-000000000002",
        documents: [
          {
            purpose: "terms",
            version: "terms-v0",
            digest: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          },
          {
            purpose: "privacy",
            version: "test-privacy-1",
            digest: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          },
        ],
        adultConfirmed: true,
      }),
    ).rejects.toBeInstanceOf(PolicyClientError);
  });

  it("keeps eligibility independent of optional choices and denies after required withdrawal", async () => {
    const provider = new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    });
    const fetchImpl = vi.fn<typeof fetch>();
    const client = new PolicyClient(provider, fetchImpl, APPLICATION_ORIGIN);
    const eligible = eligiblePolicyState() as {
      analytics: boolean;
      marketing: boolean;
      state: string;
    };

    fetchImpl.mockResolvedValueOnce(
      jsonResponse({ ...eligible, analytics: false, marketing: false }),
    );
    const denied = await client.request("choices", {
      operationId: "00000000-0000-4000-8000-000000000011",
      analytics: false,
      marketing: false,
    });
    expect(denied.state).toBe("eligible");
    expect(requestPathname(fetchImpl.mock.calls[0]?.[0] ?? "")).toBe(
      ACCOUNT_POLICY_CHOICES_PATH,
    );

    fetchImpl.mockResolvedValueOnce(
      jsonResponse(readPolicyFixture("states/consent-required-missing-evidence.json")),
    );
    const withdrawn = await client.request("withdraw", {
      operationId: "00000000-0000-4000-8000-000000000021",
      purpose: "terms",
    });
    expect(withdrawn.state).toBe("consent_required");
    expect(requestPathname(fetchImpl.mock.calls[1]?.[0] ?? "")).toBe(
      ACCOUNT_POLICY_WITHDRAW_PATH,
    );
  });
});

describe("US1 AccountGate evidence and empty-registry mounting", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("does not mount onboarding for a bare token (SC-001)", async () => {
    const fetchImpl = vi.fn<typeof fetch>();
    const wrapper = mountGate(
      fetchImpl,
      new FakeAuthTokenProvider({ kind: "absent" }),
    );
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).not.toBe(
      "eligible",
    );
    expect(fetchImpl).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("does not mount onboarding for empty registry / policy_unavailable (FR-012)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(readPolicyFixture("states/policy-unavailable.json"));
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
        "policy_unavailable",
      );
    });
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.text()).toContain("Доступ пока недоступен");
    wrapper.unmount();
  });

  it("does not mount onboarding for outdated required versions (FM-003)", async () => {
    const currentRequired = {
      ...(eligiblePolicyState() as Record<string, unknown>),
      state: "consent_required",
      adultConfirmed: false,
    };
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(currentRequired);
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
        "consent_required",
      );
    });
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.text()).toContain("test-terms-1");
    wrapper.unmount();
  });

  it("unmounts onboarding after required withdrawal", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async (input) => {
      if (isAccountPolicySyncRequest(input)) {
        return jsonResponse(eligiblePolicyState());
      }
      if (requestPathname(input) === ACCOUNT_POLICY_WITHDRAW_PATH) {
        return jsonResponse(
          readPolicyFixture("states/consent-required-missing-evidence.json"),
        );
      }
      throw new Error(`unexpected path ${requestPathname(input)}`);
    });
    const wrapper = mountGate(fetchImpl);
    await flushPromises();
    await vi.waitFor(() => {
      expect(wrapper.find(".onboarding-probe").exists()).toBe(true);
    });
    const withdrawTerms = wrapper
      .findAll(".account-gate__button")
      .find((button) => button.text().includes("принятие условий"));
    expect(withdrawTerms).toBeDefined();
    await withdrawTerms?.trigger("click");
    await flushPromises();
    expect(wrapper.find(".onboarding-probe").exists()).toBe(false);
    expect(wrapper.get(".account-gate").attributes("data-policy-state")).toBe(
      "consent_required",
    );
    wrapper.unmount();
  });
});
