/**
 * k6 capacity scenario for language-profile onboarding (T291).
 *
 * SC-007 / CL-002: 25 concurrent onboarding sessions; 95% of compatible screens
 * interactive within 2s; 99% of saves terminal within 2s.
 * Quickstart §10: record same-origin browser (SPA shell + hashed assets) and
 * API (screen resolve + profile save) measurements.
 *
 * FR-COST-002 / FR-COST-001: this script is the approved workload only. It
 * does not project monthly cost, does not decide AI/media absence, and calls
 * no AI or paid media endpoints. Cost and zero-AI evidence remain later tasks.
 *
 * Threshold evaluation of p95/p99 against the 2s gates is also consumed by
 * the later parser; this file still declares the SC-007 thresholds so the
 * k6 summary JSON carries them.
 *
 * Auth tokens are supplied at runtime. They are never logged, never used as
 * metric labels, and never invented. Distinct bearers are required so 25
 * sessions are 25 owners (per-user mutation quota is 10/min).
 *
 * Environment:
 *   LEWO_K6_BASE_URL              Default http://app:8080 (Compose network)
 *   LEWO_K6_BEARER_TOKENS         JSON array or newline-separated bearers
 *   LEWO_K6_BEARER_TOKENS_FILE    JSON array or one bearer per line
 *   LEWO_K6_SUMMARY_PATH          Optional handleSummary JSON path
 *
 * Do not run with --http-debug: k6 would print Authorization headers.
 */

import http from "k6/http";
import { check, fail } from "k6";
import { Counter, Trend } from "k6/metrics";
import crypto from "k6/crypto";
import exec from "k6/execution";

export const CONCURRENT_SESSIONS = 25;
export const INTERACTIVE_P95_MS = 2000;
export const SAVE_P99_MS = 2000;

const REQUEST_TIMEOUT = "10s";
const MAX_SAME_ORIGIN_ASSETS = 16;

const SCREEN_RESOLVE_PATH = "/api/v1/onboarding/screen-documents:resolve";
const LANGUAGE_PROFILE_MUTATIONS_PATH = "/api/v1/language-profile/mutations";

/** Reviewed catalogue v2 option IDs (en native, ru learning, sr-Latn target). */
const NATIVE_LANGUAGE_OPTION_ID = "1d58cb8a-8e79-4a42-9e51-8ce19019b980";
const LEARNING_LANGUAGE_OPTION_ID = "5e3a8df3-4fc2-46b8-ae5d-2d4c91a66e70";
const TARGET_LANGUAGE_OPTION_ID = "8d13dd39-3f3c-43c9-a807-94d5c9858b95";

const CLIENT_CAPABILITIES = {
  contractMajor: 1,
  platform: "web",
  applicationVersion: "0.1.0",
  requestedPresentationLocale: "en",
  documentSchemaVersions: ["1"],
  supportedComponents: [
    "role_explanation",
    "language_role_selector",
    "compact_language_profile_selector",
    "guided_language_profile_selection_fallback",
    "language_profile_confirmation",
    "language_profile_submission",
    "text_notice_fallback",
    "native_language_selector_fallback",
    "learning_language_selector_fallback",
    "target_language_selector_fallback",
    "profile_summary_fallback",
    "submission_fallback",
    "progress_indicator",
    "validation_summary",
  ],
  supportedActions: [
    "advance",
    "go_back",
    "confirm_role",
    "submit_language_profile",
    "exit_onboarding",
  ],
  supportedVariants: ["default", "guided", "compact"],
  supportedLocales: ["en", "ar", "he"],
};

const TOKEN_FILE_CONTENTS = __ENV.LEWO_K6_BEARER_TOKENS_FILE
  ? open(__ENV.LEWO_K6_BEARER_TOKENS_FILE)
  : "";

const interactiveLatency = new Trend("onboarding_interactive", true);
const saveLatency = new Trend("onboarding_save", true);
const completedSessions = new Counter("onboarding_sessions");

export const options = {
  scenarios: {
    onboarding_capacity: {
      executor: "per-vu-iterations",
      vus: CONCURRENT_SESSIONS,
      iterations: 1,
      maxDuration: "2m",
    },
  },
  thresholds: {
    onboarding_interactive: [`p(95)<${INTERACTIVE_P95_MS}`],
    onboarding_save: [`p(99)<${SAVE_P99_MS}`],
    onboarding_sessions: [`count==${CONCURRENT_SESSIONS}`],
    checks: ["rate==1"],
  },
  summaryTrendStats: ["min", "avg", "med", "p(95)", "p(99)", "max", "count"],
};

function defaultBaseUrl() {
  const raw = __ENV.LEWO_K6_BASE_URL;
  if (typeof raw === "string" && raw.length > 0) {
    return raw.replace(/\/+$/, "");
  }
  return "http://app:8080";
}

function uniqueTokenCount(tokens) {
  const seen = {};
  for (let i = 0; i < tokens.length; i += 1) {
    seen[tokens[i]] = true;
  }
  return Object.keys(seen).length;
}

function splitTokenText(text) {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return [];
  }
  if (trimmed.charAt(0) === "[") {
    let parsed;
    try {
      parsed = JSON.parse(trimmed);
    } catch (_err) {
      fail("bearer token source is not valid JSON");
    }
    if (!Array.isArray(parsed)) {
      fail("bearer token JSON must be an array");
    }
    const tokens = [];
    for (let i = 0; i < parsed.length; i += 1) {
      if (typeof parsed[i] !== "string" || parsed[i].length === 0) {
        fail("bearer token JSON array entries must be non-empty strings");
      }
      tokens.push(parsed[i]);
    }
    return tokens;
  }
  return trimmed.split(/\r?\n/).map((line) => line.trim()).filter((line) => line.length > 0);
}

function loadTokens() {
  const fromFile = splitTokenText(TOKEN_FILE_CONTENTS);
  if (fromFile.length > 0) {
    return fromFile;
  }
  const fromEnv = __ENV.LEWO_K6_BEARER_TOKENS;
  if (typeof fromEnv === "string" && fromEnv.length > 0) {
    return splitTokenText(fromEnv);
  }
  return [];
}

function uuidV4() {
  const view = new Uint8Array(crypto.randomBytes(16));
  const bytes = [];
  for (let i = 0; i < 16; i += 1) {
    bytes.push(view[i]);
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  let hex = "";
  for (let i = 0; i < bytes.length; i += 1) {
    hex += (bytes[i] + 0x100).toString(16).slice(1);
  }
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function isUuidV4(value) {
  return (
    typeof value === "string" &&
    /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(
      value,
    )
  );
}

function jsonHeaders(token) {
  return {
    Authorization: `Bearer ${token}`,
    "Content-Type": "application/json",
    Accept: "application/json",
  };
}

function params(name, extra) {
  const headers = extra && extra.headers ? extra.headers : {};
  return {
    timeout: REQUEST_TIMEOUT,
    tags: { name },
    headers,
  };
}

function parseJson(response) {
  try {
    return response.json();
  } catch (_err) {
    return null;
  }
}

function sameOriginAssetPaths(html) {
  if (typeof html !== "string" || html.length === 0) {
    return [];
  }
  const paths = [];
  const seen = {};
  const pattern = /(?:src|href)="(\/(?:assets\/)?[^"?#]+\.(?:js|css))"/g;
  let match = pattern.exec(html);
  while (match !== null && paths.length < MAX_SAME_ORIGIN_ASSETS) {
    const path = match[1];
    if (!seen[path]) {
      seen[path] = true;
      paths.push(path);
    }
    match = pattern.exec(html);
  }
  return paths;
}

function probe(baseUrl, path, name) {
  const response = http.get(`${baseUrl}${path}`, params(name));
  return response.status === 200;
}

export function setup() {
  const tokens = loadTokens();
  if (tokens.length < CONCURRENT_SESSIONS) {
    fail(
      `need ${CONCURRENT_SESSIONS} bearer tokens for concurrent onboarding sessions`,
    );
  }
  if (uniqueTokenCount(tokens) < CONCURRENT_SESSIONS) {
    fail(
      `need ${CONCURRENT_SESSIONS} distinct bearer tokens; reused identities are not concurrent sessions`,
    );
  }

  const baseUrl = defaultBaseUrl();
  if (!probe(baseUrl, "/live", "onboarding_live")) {
    fail("application /live did not return HTTP 200");
  }
  if (!probe(baseUrl, "/ready", "onboarding_ready")) {
    fail("application /ready did not return HTTP 200");
  }

  return {
    baseUrl,
    tokens: tokens.slice(0, CONCURRENT_SESSIONS),
  };
}

function compatibleScreen(body) {
  if (body === null || typeof body !== "object") {
    return false;
  }
  if (
    !isUuidV4(body.screenDocumentId) ||
    !isUuidV4(body.onboardingSessionId) ||
    !isUuidV4(body.operationId) ||
    !isUuidV4(body.correlationId)
  ) {
    return false;
  }
  if (!Array.isArray(body.requiredSections) || body.requiredSections.length < 1) {
    return false;
  }
  return true;
}

function terminalSave(body) {
  if (body === null || typeof body !== "object") {
    return false;
  }
  if (body.kind !== "accepted" && body.kind !== "unchanged") {
    return false;
  }
  if (typeof body.terminalAt !== "string" || body.terminalAt.length === 0) {
    return false;
  }
  return true;
}

export default function (data) {
  const token = data.tokens[exec.vu.idInTest - 1];
  if (typeof token !== "string" || token.length === 0) {
    fail("missing bearer for virtual user");
  }

  const operationId = uuidV4();
  if (!isUuidV4(operationId)) {
    fail("operationId entropy was not RFC 4122 version 4");
  }

  const interactiveStarted = Date.now();
  const shell = http.get(data.baseUrl + "/", params("onboarding_spa_shell"));
  const shellOk = check(shell, {
    "spa shell is HTTP 200": (res) => res.status === 200,
  });

  const assetPaths = sameOriginAssetPaths(shell.body);
  const assetReqs = [];
  for (let i = 0; i < assetPaths.length; i += 1) {
    assetReqs.push({
      method: "GET",
      url: `${data.baseUrl}${assetPaths[i]}`,
      params: params("onboarding_spa_asset"),
    });
  }
  const assetResponses = assetReqs.length > 0 ? http.batch(assetReqs) : [];
  let assetsOk = true;
  for (let i = 0; i < assetResponses.length; i += 1) {
    if (assetResponses[i].status !== 200) {
      assetsOk = false;
    }
  }
  check({ assetsOk }, {
    "spa hashed assets are HTTP 200": (value) => value.assetsOk === true,
  });

  const resolve = http.post(
    `${data.baseUrl}${SCREEN_RESOLVE_PATH}`,
    JSON.stringify({
      operationId,
      capabilities: CLIENT_CAPABILITIES,
    }),
    params("onboarding_screen_resolve", { headers: jsonHeaders(token) }),
  );
  const resolveBody = parseJson(resolve);
  const screenOk = check(resolve, {
    "screen resolve is HTTP 200": (res) => res.status === 200,
    "screen document is compatible": () => compatibleScreen(resolveBody),
    "screen operationId matches client mint": () =>
      resolveBody !== null && resolveBody.operationId === operationId,
  });

  if (shellOk && assetsOk && screenOk && compatibleScreen(resolveBody)) {
    interactiveLatency.add(Date.now() - interactiveStarted);
  } else {
    return;
  }

  const saveStarted = Date.now();
  const mutation = http.post(
    `${data.baseUrl}${LANGUAGE_PROFILE_MUTATIONS_PATH}`,
    JSON.stringify({
      operationId,
      screenDocumentId: resolveBody.screenDocumentId,
      onboardingSessionId: resolveBody.onboardingSessionId,
      correlationId: resolveBody.correlationId,
      nativeLanguageOptionId: NATIVE_LANGUAGE_OPTION_ID,
      learningLanguageOptionId: LEARNING_LANGUAGE_OPTION_ID,
      targetLanguageOptionIds: [TARGET_LANGUAGE_OPTION_ID],
    }),
    params("onboarding_profile_save", { headers: jsonHeaders(token) }),
  );
  const mutationBody = parseJson(mutation);
  const saveOk = check(mutation, {
    "profile save is HTTP 200": (res) => res.status === 200,
    "profile save is terminal": () => terminalSave(mutationBody),
    "profile save omits owner identifiers": () =>
      mutationBody !== null &&
      mutationBody.productUserId === undefined &&
      mutationBody.accountBindingId === undefined,
  });

  if (saveOk && terminalSave(mutationBody)) {
    saveLatency.add(Date.now() - saveStarted);
    completedSessions.add(1);
  }
}

function metricP(data, name, stat) {
  const metric = data.metrics[name];
  if (!metric || !metric.values || typeof metric.values[stat] !== "number") {
    return null;
  }
  return metric.values[stat];
}

export function handleSummary(data) {
  const summary = {
    scenario: "onboarding_capacity",
    concurrentSessions: CONCURRENT_SESSIONS,
    interactiveP95Ms: metricP(data, "onboarding_interactive", "p(95)"),
    saveP99Ms: metricP(data, "onboarding_save", "p(99)"),
    completedSessions: metricP(data, "onboarding_sessions", "count"),
    thresholds: {
      interactiveP95Ms: INTERACTIVE_P95_MS,
      saveP99Ms: SAVE_P99_MS,
    },
  };

  const outputs = {
    stdout: `${JSON.stringify(summary)}\n`,
  };
  const summaryPath = __ENV.LEWO_K6_SUMMARY_PATH;
  if (typeof summaryPath === "string" && summaryPath.length > 0) {
    outputs[summaryPath] = JSON.stringify(data);
  }
  return outputs;
}
