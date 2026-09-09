import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FakeAuthTokenProvider, FAKE_AUTH_TOKEN } from "@/app/auth/fake_auth_token_provider";
import { AuthenticatedApiClient } from "@/shared/contracts/api_client";
import { parseOnboardingEvent } from "@/shared/contracts/validate";
import {
  emitGatedExperimentVariantRendered,
  evaluateExposureGate,
  observeExposureEvidence,
  type ExposureGateSubject,
  type GatedExperimentVariantRenderedInput,
} from "@/features/onboarding/application/exposure_gate";
import {
  ONBOARDING_EVENTS_PATH,
  type ExperimentEventContext,
  type RenderTimingEvidence,
} from "@/features/onboarding/application/events";

const APPLICATION_ORIGIN = "https://app.example.test";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function asRecord(value: unknown): Record<string, unknown> {
  expect(value).toBeTypeOf("object");
  expect(value).not.toBeNull();
  return value as Record<string, unknown>;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function createClient(fetchImpl: typeof fetch): AuthenticatedApiClient {
  return new AuthenticatedApiClient({
    auth: new FakeAuthTokenProvider({
      kind: "valid",
      token: FAKE_AUTH_TOKEN,
    }),
    fetch: fetchImpl,
    origin: APPLICATION_ORIGIN,
  });
}

function mountHost(html: string): HTMLElement {
  const staging = document.createElement("div");
  staging.innerHTML = html.trim();
  const host = staging.firstElementChild;
  expect(host).toBeInstanceOf(HTMLElement);
  document.body.append(host as HTMLElement);
  return host as HTMLElement;
}

function fixtureTiming(): RenderTimingEvidence {
  const fixture = asRecord(readFixture("events/experiment-variant-rendered.json"));
  const evidence = asRecord(fixture.renderEvidence);
  return evidence.timing as RenderTimingEvidence;
}

function requireElement(host: Element, selector: string): HTMLElement {
  const element = host.querySelector(selector);
  expect(element).toBeInstanceOf(HTMLElement);
  return element as HTMLElement;
}

function subject(
  host: Element | null | undefined,
  requiredControls: ExposureGateSubject["requiredControls"],
): ExposureGateSubject {
  return { host, requiredControls };
}

function gatedInput(
  host: Element | null | undefined,
  requiredControls: GatedExperimentVariantRenderedInput["requiredControls"] = [],
): GatedExperimentVariantRenderedInput {
  const fixture = asRecord(readFixture("events/experiment-variant-rendered.json"));
  return {
    eventId: String(fixture.eventId),
    occurredAt: String(fixture.occurredAt),
    onboardingSessionId: String(fixture.onboardingSessionId),
    applicationVersion: String(fixture.applicationVersion),
    screenDocumentId: String(fixture.screenDocumentId),
    correlationId: String(fixture.correlationId),
    operationId: String(fixture.operationId),
    experiment: fixture.experiment as ExperimentEventContext,
    host,
    requiredControls,
    timing: fixtureTiming(),
  };
}

describe("exposure gate (FR-EXP-007, RISK-007)", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("passes when the named required interactive control is visible, in the accessibility tree, and keyboard-operable", () => {
    const host = mountHost(
      `<section>
        <h2 tabindex="-1">Language roles</h2>
        <button type="button">Continue</button>
      </section>`,
    );

    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );

    expect(evaluation).toEqual({
      ok: true,
      visible: true,
      inAccessibilityTree: true,
      operable: true,
    });
  });

  it("rejects a missing host without treating assignment as exposure (RISK-007, FR-EXP-006)", async () => {
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const observation = observeExposureEvidence(null);

    expect(observation).toEqual({
      visible: false,
      inAccessibilityTree: false,
      operable: false,
    });
    expect(evaluateExposureGate(undefined).reason).toBe("missing_host");

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(null, []),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("missing_host");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects a host that has a descendant button but no named required control", async () => {
    const host = mountHost(
      `<section>
        <button type="button">Continue</button>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));

    const evaluation = evaluateExposureGate(subject(host, []));
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("missing_required_control");
      expect(evaluation.visible).toBe(false);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, []),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("missing_required_control");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects a disconnected host (FM-EXP-001 assigned but not rendered)", () => {
    const host = document.createElement("section");
    host.innerHTML = `<button type="button">Continue</button>`;
    const required = host.querySelector("button");
    expect(required).toBeInstanceOf(HTMLElement);

    const evaluation = evaluateExposureGate(subject(host, required));

    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_visible");
      expect(evaluation.visible).toBe(false);
      expect(evaluation.operable).toBe(false);
    }
  });

  it.each([
    ["display:none", `<section style="display:none"><button type="button">Continue</button></section>`],
    ["visibility:hidden", `<section style="visibility:hidden"><button type="button">Continue</button></section>`],
    ["hidden attribute", `<section hidden><button type="button">Continue</button></section>`],
    ["opacity:0", `<section style="opacity:0"><button type="button">Continue</button></section>`],
  ])("rejects visually hidden required content (%s)", (_label, html) => {
    const host = mountHost(html);
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_visible");
      expect(evaluation.visible).toBe(false);
    }
  });

  it("rejects content excluded from the accessibility tree (aria-hidden)", () => {
    const host = mountHost(
      `<section aria-hidden="true"><button type="button">Continue</button></section>`,
    );
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_in_accessibility_tree");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(false);
    }
  });

  it("rejects inert content as not in the accessibility tree and not operable", () => {
    const host = mountHost(
      `<section inert><button type="button">Continue</button></section>`,
    );
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.inAccessibilityTree).toBe(false);
      expect(evaluation.operable).toBe(false);
    }
  });

  it("rejects a visible in-tree host whose required action is disabled (not operable)", () => {
    const host = mountHost(
      `<section>
        <h2>Choose languages</h2>
        <button type="button" disabled>Continue</button>
      </section>`,
    );
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_operable");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(true);
      expect(evaluation.operable).toBe(false);
    }
  });

  it("rejects aria-disabled required actions", () => {
    const host = mountHost(
      `<section>
        <button type="button" aria-disabled="true">Continue</button>
      </section>`,
    );
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "button")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_operable");
    }
  });

  it("rejects a disabled select with otherwise enabled options and does not POST", async () => {
    const host = mountHost(
      `<section>
        <select disabled>
          <option>Choose</option>
        </select>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));

    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "select")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_operable");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(true);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, requireElement(host, "select")),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_operable");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects a visible in-tree host whose enabled required child is hidden and does not POST", async () => {
    const host = mountHost(
      `<section>
        <h2>Language roles</h2>
        <button type="button" style="display:none">Continue</button>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const required = requireElement(host, "button");

    const evaluation = evaluateExposureGate(subject(host, required));
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_visible");
      expect(evaluation.visible).toBe(false);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, required),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_visible");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("rejects a visible in-tree host whose enabled required child is aria-hidden and does not POST", async () => {
    const host = mountHost(
      `<section>
        <h2>Language roles</h2>
        <button type="button" aria-hidden="true">Continue</button>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const required = requireElement(host, "button");

    const evaluation = evaluateExposureGate(subject(host, required));
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_in_accessibility_tree");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(false);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, required),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_in_accessibility_tree");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("does not treat a tabindex=-1 heading as the required operable action", () => {
    const host = mountHost(`<section><h2 tabindex="-1">Language roles</h2></section>`);
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "h2")),
    );
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_operable");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(true);
    }
  });

  it.each([
    [
      "hidden",
      `<section>
        <button type="button">Help</button>
        <button type="button" data-required="true" style="display:none">Continue</button>
      </section>`,
      "not_visible",
    ],
    [
      "aria-hidden",
      `<section>
        <button type="button">Help</button>
        <button type="button" data-required="true" aria-hidden="true">Continue</button>
      </section>`,
      "not_in_accessibility_tree",
    ],
    [
      "inert",
      `<section>
        <button type="button">Help</button>
        <div inert>
          <button type="button" data-required="true">Continue</button>
        </div>
      </section>`,
      "not_in_accessibility_tree",
    ],
    [
      "disabled",
      `<section>
        <button type="button">Help</button>
        <button type="button" data-required="true" disabled>Continue</button>
      </section>`,
      "not_operable",
    ],
  ])(
    "does not POST when an ancillary control is operable but the required control is %s",
    async (_label, html, rejection) => {
      const host = mountHost(html);
      const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
      const required = requireElement(host, "[data-required='true']");

      const evaluation = evaluateExposureGate(subject(host, required));
      expect(evaluation.ok).toBe(false);
      if (!evaluation.ok) {
        expect(evaluation.reason).toBe(rejection);
        expect(evaluation.operable).toBe(false);
      }

      const result = await emitGatedExperimentVariantRendered(
        createClient(fetchImpl),
        gatedInput(host, required),
      );

      expect(result.ok).toBe(false);
      if (!result.ok) {
        expect(result.reason).toBe("exposure_gate_rejected");
        if (result.reason === "exposure_gate_rejected") {
          expect(result.rejection).toBe(rejection);
        }
      }
      expect(fetchImpl).not.toHaveBeenCalled();
    },
  );

  it("does not POST for a plain tabindex=0 element without interactive semantics", async () => {
    const host = mountHost(
      `<section>
        <div tabindex="0">Focusable copy</div>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const required = requireElement(host, "[tabindex='0']");

    const evaluation = evaluateExposureGate(subject(host, required));
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_operable");
      expect(evaluation.visible).toBe(true);
      expect(evaluation.inAccessibilityTree).toBe(true);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, required),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_operable");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("does not POST when a focusable non-interactive element is named while a hidden required button exists", async () => {
    const host = mountHost(
      `<section>
        <div tabindex="0">Skip chrome</div>
        <button type="button" style="display:none">Continue</button>
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const decoy = requireElement(host, "[tabindex='0']");

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, decoy),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_operable");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("does not POST when a required-control collection includes a hidden member beside an operable sibling", async () => {
    const host = mountHost(
      `<section>
        <button type="button" data-required="continue">Continue</button>
        <input type="radio" data-required="choice" name="role" value="native" style="display:none">
      </section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));
    const required = [
      requireElement(host, "[data-required='continue']"),
      requireElement(host, "[data-required='choice']"),
    ];

    const evaluation = evaluateExposureGate(subject(host, required));
    expect(evaluation.ok).toBe(false);
    if (!evaluation.ok) {
      expect(evaluation.reason).toBe("not_visible");
      expect(evaluation.visible).toBe(false);
      expect(evaluation.operable).toBe(false);
    }

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, required),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
      if (result.reason === "exposure_gate_rejected") {
        expect(result.rejection).toBe("not_visible");
      }
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("accepts an explicit ARIA button that is keyboard-focusable", () => {
    const host = mountHost(
      `<section>
        <div role="button" tabindex="0">Continue</div>
      </section>`,
    );
    const evaluation = evaluateExposureGate(
      subject(host, requireElement(host, "[role='button']")),
    );
    expect(evaluation).toEqual({
      ok: true,
      visible: true,
      inAccessibilityTree: true,
      operable: true,
    });
  });

  it("emits experiment_variant_rendered only after the three predicates pass (FR-EXP-007/009)", async () => {
    const host = mountHost(
      `<section>
        <button type="button">Continue</button>
      </section>`,
    );
    const fixture = asRecord(readFixture("events/experiment-variant-rendered.json"));
    const fetchImpl = vi.fn<typeof fetch>(async () =>
      jsonResponse(readFixture("ingestion/counted.json")),
    );
    const required = requireElement(host, "button");

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, required),
    );

    expect(result.ok).toBe(true);
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    const input = fetchImpl.mock.calls[0]?.[0];
    expect(input).toBeInstanceOf(URL);
    expect((input as URL).pathname).toBe(ONBOARDING_EVENTS_PATH);
    const posted = asRecord(
      JSON.parse(String(fetchImpl.mock.calls[0]?.[1]?.body)),
    );
    expect(posted.eventType).toBe("experiment_variant_rendered");
    expect(posted.renderEvidence).toEqual({
      visible: true,
      inAccessibilityTree: true,
      operable: true,
      timing: asRecord(fixture.renderEvidence).timing,
    });
    expect(parseOnboardingEvent(posted).ok).toBe(true);
  });

  it("does not POST when visual evidence is missing even with assignment identifiers", async () => {
    const host = mountHost(
      `<section hidden><button type="button">Continue</button></section>`,
    );
    const fetchImpl = vi.fn<typeof fetch>(async () => jsonResponse({}));

    const result = await emitGatedExperimentVariantRendered(
      createClient(fetchImpl),
      gatedInput(host, requireElement(host, "button")),
    );

    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe("exposure_gate_rejected");
    }
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});
