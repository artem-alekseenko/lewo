/**
 * k6 capacity scenario for vocabulary lookup and save (018 SC-002).
 *
 * 25 users for 5 minutes. Every 6 seconds each user looks up one English word and
 * saves one entry. Half of the lookups repeat a stored word; the other half use a
 * form that was never looked up before, so storage and the dictionary snapshot are
 * both read and a lookup record is written.
 *
 * Needs an active fixture snapshot, LEWO_VOCABULARY_ENABLED=true and 25 onboarded
 * users with English in their language set. Saving a concept again returns the
 * existing entry (200), as the fixture has only a few words.
 *
 * Each virtual user sends its own `Forwarded` address, as the reverse proxy does for
 * 25 separate users. The application honours it only when k6 is the trusted proxy
 * peer (deploy/k6/vocabulary.compose.yaml); otherwise the per-address limit of 120
 * requests a minute rejects most of the load.
 *
 * Environment: see deploy/scripts/run-k6.sh. Tokens are never logged or used as
 * metric labels. Do not run with --http-debug: k6 would print Authorization headers.
 */

import http from "k6/http";
import { fail, sleep } from "k6";
import { Counter, Rate, Trend } from "k6/metrics";
import crypto from "k6/crypto";
import exec from "k6/execution";

export const CONCURRENT_USERS = 25;
export const DURATION = "5m";
export const ITERATION_SECONDS = 6;
export const P95_MS = 500;
export const MAX_ERROR_RATE = 0.005;

const LOOKUPS_PATH = "/api/v1/vocabulary/lookups";
const ENTRIES_PATH = "/api/v1/vocabulary/entries";
const LANGUAGE = "en";
/** English words of backend/crates/lewo_tests/fixtures/wiktextract/v1.jsonl.gz. */
const FIXTURE_WORDS = ["dog", "cat", "fish", "horse", "fixture-no-he"];

const TOKEN_TEXT = __ENV.LEWO_K6_BEARER_TOKENS_FILE
  ? open(__ENV.LEWO_K6_BEARER_TOKENS_FILE)
  : __ENV.LEWO_K6_BEARER_TOKENS || "";

const lookupLatency = new Trend("vocabulary_lookup", true);
const saveLatency = new Trend("vocabulary_save", true);
const errors = new Rate("vocabulary_errors");
const storedLookups = new Rate("vocabulary_stored_lookups");
const rateLimited = new Counter("vocabulary_rate_limited");

export const options = {
  scenarios: {
    vocabulary_capacity: {
      executor: "constant-vus",
      vus: CONCURRENT_USERS,
      duration: DURATION,
    },
  },
  thresholds: {
    vocabulary_lookup: [`p(95)<${P95_MS}`],
    vocabulary_save: [`p(95)<${P95_MS}`],
    vocabulary_errors: [`rate<${MAX_ERROR_RATE}`],
  },
  summaryTrendStats: ["min", "avg", "med", "p(95)", "p(99)", "max", "count"],
};

function loadTokens() {
  const text = TOKEN_TEXT.trim();
  const tokens = text.startsWith("[")
    ? JSON.parse(text)
    : text.split(/\r?\n/).map((line) => line.trim()).filter((line) => line !== "");
  if (new Set(tokens).size < CONCURRENT_USERS) {
    fail(`need ${CONCURRENT_USERS} distinct bearer tokens`);
  }
  return tokens.slice(0, CONCURRENT_USERS);
}

function randomHex(bytes) {
  return Array.from(new Uint8Array(crypto.randomBytes(bytes)))
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

function uuidV4() {
  const hex = randomHex(16);
  const variant = ((parseInt(hex[16], 16) & 0x3) | 0x8).toString(16);
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-4${hex.slice(13, 16)}-${variant}${hex.slice(17, 20)}-${hex.slice(20)}`;
}

function post(baseUrl, path, user, body) {
  return http.post(`${baseUrl}${path}`, JSON.stringify(body), {
    timeout: "10s",
    tags: { name: path },
    headers: {
      Authorization: `Bearer ${user.token}`,
      "Content-Type": "application/json",
      Forwarded: `for=${user.address}`,
    },
  });
}

function parseJson(response) {
  try {
    return response.json();
  } catch (_err) {
    return null;
  }
}

/** Selections the web client would save: the typed sense and the preselected ones. */
function saveableEntry(word, result) {
  const meaning = result.meanings.find(
    (candidate) => Object.keys(candidate.preselected).length > 0,
  );
  if (meaning === undefined) {
    return null;
  }
  return {
    word,
    conceptId: meaning.conceptId,
    selections: { ...meaning.preselected, [LANGUAGE]: meaning.typed.senseId },
  };
}

/** Looks every fixture word up once per user, so those words are stored before the run. */
export function setup() {
  const baseUrl = (__ENV.LEWO_K6_BASE_URL || "http://app:8080").replace(/\/+$/, "");
  const users = loadTokens().map((token, index) => {
    const user = { token, address: `10.18.0.${index + 1}`, entries: [] };
    for (const word of FIXTURE_WORDS) {
      const response = post(baseUrl, LOOKUPS_PATH, user, { language: LANGUAGE, form: word });
      if (response.status !== 200) {
        fail(`setup lookup returned HTTP ${response.status} for user ${index + 1}`);
      }
      const entry = saveableEntry(word, response.json());
      if (entry !== null) {
        user.entries.push(entry);
      }
    }
    if (user.entries.length === 0) {
      fail(`no fixture word has a translation in the language set of user ${index + 1}`);
    }
    return user;
  });
  return { baseUrl, users };
}

/** Records one request. Only successful requests count towards latency. */
function record(response, ok, latency) {
  errors.add(!ok);
  if (ok) {
    latency.add(response.timings.duration);
  } else if (response.status === 429) {
    rateLimited.add(1);
  }
}

export default function (data) {
  const started = Date.now();
  const user = data.users[exec.vu.idInTest - 1];
  const iteration = exec.vu.iterationInScenario;
  const entry = user.entries[Math.floor(iteration / 2) % user.entries.length];

  // Half of the users start with a stored word, so every round is an even mix.
  const stored = (exec.vu.idInTest + iteration) % 2 === 0;
  const lookup = post(data.baseUrl, LOOKUPS_PATH, user, {
    language: LANGUAGE,
    form: stored ? entry.word : `load-${randomHex(8)}`,
  });
  const result = parseJson(lookup);
  const expected = stored ? ["found", "partial"] : ["not_found"];
  const lookupOk =
    lookup.status === 200 && result !== null && expected.includes(result.outcome);
  storedLookups.add(stored);
  record(lookup, lookupOk, lookupLatency);

  if (lookupOk) {
    const save = post(data.baseUrl, ENTRIES_PATH, user, {
      operationId: uuidV4(),
      languageSetVersion: result.languageSetVersion,
      typedLanguage: LANGUAGE,
      conceptId: entry.conceptId,
      selections: entry.selections,
    });
    record(save, save.status === 200 || save.status === 201, saveLatency);
  }

  sleep(Math.max(0, ITERATION_SECONDS - (Date.now() - started) / 1000));
}

export function handleSummary(data) {
  const value = (name, stat) => data.metrics[name]?.values[stat] ?? null;
  const summary = {
    scenario: "vocabulary_capacity",
    concurrentUsers: CONCURRENT_USERS,
    duration: DURATION,
    lookupP95Ms: value("vocabulary_lookup", "p(95)"),
    lookups: value("vocabulary_lookup", "count"),
    saveP95Ms: value("vocabulary_save", "p(95)"),
    saves: value("vocabulary_save", "count"),
    storedLookupRate: value("vocabulary_stored_lookups", "rate"),
    errorRate: value("vocabulary_errors", "rate"),
    rateLimited: value("vocabulary_rate_limited", "count") ?? 0,
    thresholds: { p95Ms: P95_MS, errorRate: MAX_ERROR_RATE },
  };
  const outputs = { stdout: `${JSON.stringify(summary)}\n` };
  if (__ENV.LEWO_K6_SUMMARY_PATH) {
    outputs[__ENV.LEWO_K6_SUMMARY_PATH] = JSON.stringify(summary);
  }
  return outputs;
}
