import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import {
  createSemanticActionDispatcher,
  dispatchSemanticAction,
  type AllowlistedDispatchedAction,
  type SemanticActionHandlers,
} from "@/features/onboarding/application/action_dispatch";
import { parseScreenDocument } from "@/shared/contracts/validate";
import {
  SCREEN_ACTION_TYPES,
  classifyDeclarativeAction,
  readScreenAllowlists,
  type ScreenAllowlistsView,
  type ScreenActionType,
} from "@/features/onboarding/interface/renderer/registry";

const FIXTURES_ROOT = join(
  import.meta.dirname,
  "../../../specs/001-language-profile-onboarding/contracts/fixtures/v1",
);

function readFixture(relativePath: string): unknown {
  return JSON.parse(readFileSync(join(FIXTURES_ROOT, relativePath), "utf8"));
}

function guidedAllowlists(): ScreenAllowlistsView {
  const parsed = parseScreenDocument(
    readFixture("screen-document/guided-without-assignment-no-timing-anchor.json"),
  );
  expect(parsed.ok).toBe(true);
  if (!parsed.ok) {
    throw new Error("expected guided fixture to parse");
  }
  const allowlists = readScreenAllowlists(parsed.value);
  expect(allowlists).toBeDefined();
  if (allowlists === undefined) {
    throw new Error("expected allowlists");
  }
  return allowlists;
}

function screenAction(
  actionType: ScreenActionType,
  actionId = `${actionType}_id`,
): Record<string, unknown> {
  return {
    actionId,
    actionType,
    label: { messageId: `action.${actionType}`, fallbackText: actionType },
    emphasis: "primary",
  };
}

function recordingHandlers(): {
  readonly handlers: SemanticActionHandlers;
  readonly calls: Partial<Record<ScreenActionType, AllowlistedDispatchedAction[]>>;
} {
  const calls: Partial<Record<ScreenActionType, AllowlistedDispatchedAction[]>> =
    {};
  const handlers = Object.fromEntries(
    SCREEN_ACTION_TYPES.map((actionType) => [
      actionType,
      (dispatched: AllowlistedDispatchedAction) => {
        const bucket = calls[actionType] ?? [];
        bucket.push(dispatched);
        calls[actionType] = bucket;
      },
    ]),
  ) as SemanticActionHandlers;
  return { handlers, calls };
}

describe("semantic action dispatch", () => {
  it("dispatches each allowlisted closed-union action to only that handler (FR-SCR-004)", () => {
    const allowlists = guidedAllowlists();
    const { handlers, calls } = recordingHandlers();

    for (const actionType of SCREEN_ACTION_TYPES) {
      expect(allowlists.actions.has(actionType)).toBe(true);
      const result = dispatchSemanticAction(
        screenAction(actionType),
        allowlists,
        handlers,
      );
      expect(result).toEqual({
        kind: "dispatched",
        actionType,
        actionId: `${actionType}_id`,
      });
      expect(calls[actionType]).toHaveLength(1);
      expect(calls[actionType]?.[0]?.actionType).toBe(actionType);
    }

    for (const actionType of SCREEN_ACTION_TYPES) {
      expect(calls[actionType]).toHaveLength(1);
    }
  });

  it("passes client-owned local context after classifying the nested action (FR-SCR-003/004)", () => {
    const allowlists = guidedAllowlists();
    const { handlers, calls } = recordingHandlers();
    const action = screenAction("confirm_role", "confirm_native");

    const result = dispatchSemanticAction(
      {
        action,
        role: "native",
        selectedOptionIds: ["en"],
      },
      allowlists,
      handlers,
    );

    expect(result).toEqual({
      kind: "dispatched",
      actionType: "confirm_role",
      actionId: "confirm_native",
    });
    expect(calls.confirm_role?.[0]).toMatchObject({
      actionId: "confirm_native",
      actionType: "confirm_role",
      localContext: {
        role: "native",
        selectedOptionIds: ["en"],
      },
    });
    expect(calls.advance).toBeUndefined();
  });

  it("does not execute unknown, non-allowlisted, or extra handler keys (FR-SCR-004/005, FM-SCR-003)", () => {
    const allowlists = guidedAllowlists();
    const advance = vi.fn();
    const forbiddenHandler = vi.fn();
    const handlers = {
      advance,
      navigate_url: forbiddenHandler,
      run_script: forbiddenHandler,
      run_command: forbiddenHandler,
    } as SemanticActionHandlers;

    const unknown = dispatchSemanticAction(
      { actionType: "navigate_url", actionId: "go", href: "https://evil.example" },
      allowlists,
      handlers,
    );
    expect(unknown).toEqual({
      kind: "rejected",
      reason: "forbidden",
      actionType: "navigate_url",
      emitDiagnostic: true,
    });

    const script = dispatchSemanticAction(
      { actionType: "run_script", actionId: "x", script: "alert(1)" },
      allowlists,
      handlers,
    );
    expect(script.kind).toBe("rejected");
    if (script.kind === "rejected") {
      expect(script.reason).toBe("forbidden");
      expect(script.emitDiagnostic).toBe(true);
    }

    const narrowed: ScreenAllowlistsView = {
      ...allowlists,
      actions: new Set(["go_back"]),
    };
    expect(
      classifyDeclarativeAction(screenAction("advance"), narrowed).kind,
    ).toBe("forbidden");
    const notOnDocument = dispatchSemanticAction(
      screenAction("advance"),
      narrowed,
      handlers,
    );
    expect(notOnDocument).toEqual({
      kind: "rejected",
      reason: "forbidden",
      actionType: "advance",
      emitDiagnostic: true,
    });

    expect(advance).not.toHaveBeenCalled();
    expect(forbiddenHandler).not.toHaveBeenCalled();
    expect(SCREEN_ACTION_TYPES).not.toContain("navigate_url");
    expect(SCREEN_ACTION_TYPES).not.toContain("run_script");
  });

  it("does not execute forbidden keys or URI values even when actionType is allowlisted (FR-SCR-005)", () => {
    const allowlists = guidedAllowlists();
    const { handlers, calls } = recordingHandlers();
    const evalSpy = vi.spyOn(globalThis, "eval");

    const withHref = dispatchSemanticAction(
      {
        ...screenAction("advance"),
        href: "javascript:alert(1)",
      },
      allowlists,
      handlers,
    );
    expect(withHref).toMatchObject({
      kind: "rejected",
      reason: "forbidden",
      actionType: "advance",
      emitDiagnostic: true,
    });

    const wrappedUrl = dispatchSemanticAction(
      {
        action: screenAction("submit_language_profile"),
        url: "https://evil.example/submit",
      },
      allowlists,
      handlers,
    );
    expect(wrappedUrl.kind).toBe("rejected");

    const command = dispatchSemanticAction(
      {
        ...screenAction("exit_onboarding"),
        command: "window.close()",
      },
      allowlists,
      handlers,
    );
    expect(command.kind).toBe("rejected");

    expect(calls.advance).toBeUndefined();
    expect(calls.submit_language_profile).toBeUndefined();
    expect(calls.exit_onboarding).toBeUndefined();
    expect(evalSpy).not.toHaveBeenCalled();
    evalSpy.mockRestore();
  });

  it("fails closed when the allowlisted handler is missing and does not invent a command", () => {
    const allowlists = guidedAllowlists();
    const result = dispatchSemanticAction(
      screenAction("go_back"),
      allowlists,
      {},
    );
    expect(result).toEqual({
      kind: "rejected",
      reason: "missing_handler",
      actionType: "go_back",
      emitDiagnostic: true,
    });
  });

  it("rejects an allowlisted type that is missing schema actionId", () => {
    const allowlists = guidedAllowlists();
    const { handlers, calls } = recordingHandlers();
    const result = dispatchSemanticAction(
      { actionType: "advance", label: { messageId: "x", fallbackText: "Go" } },
      allowlists,
      handlers,
    );
    expect(result).toEqual({
      kind: "rejected",
      reason: "forbidden",
      actionType: "advance",
      emitDiagnostic: true,
    });
    expect(calls.advance).toBeUndefined();
  });

  it("createSemanticActionDispatcher closes over handlers without a router or eval", () => {
    const allowlists = guidedAllowlists();
    const { handlers, calls } = recordingHandlers();
    const dispatcher = createSemanticActionDispatcher(handlers);

    expect(
      dispatcher.dispatch(screenAction("exit_onboarding"), allowlists),
    ).toEqual({
      kind: "dispatched",
      actionType: "exit_onboarding",
      actionId: "exit_onboarding_id",
    });
    expect(calls.exit_onboarding).toHaveLength(1);
  });

  it("does not import a router, global state library, Vue, or evaluate document scripts", () => {
    const source = readFileSync(
      "src/features/onboarding/application/action_dispatch.ts",
      "utf8",
    );
    expect(source).not.toMatch(/vue-router|pinia|vuex|redux/i);
    expect(source).not.toMatch(/\bfrom\s+["']vue["']/);
    expect(source).not.toMatch(/\beval\s*\(|new Function\s*\(|document\.write/);
    expect(source).not.toMatch(/location\.|window\.open|innerHTML/);
    expect(source).toMatch(/classifyDeclarativeAction/);
    expect(source).toMatch(/dispatchSemanticAction/);
  });
});
