#!/usr/bin/env node
"use strict";

const fs = require("node:fs");
const path = require("node:path");

const EXPECTED_VERSION = "1.28.0";
const REQUIRED_PACKAGES = [
  "@temporalio/activity",
  "@temporalio/client",
  "@temporalio/testing",
  "@temporalio/worker",
  "@temporalio/workflow",
];
const FORBIDDEN_META = "temporalio";

/**
 * Exact semver: MAJOR.MINOR.PATCH with optional pre-release/build,
 * and no range operators.
 */
const EXACT_SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

function fail(reason) {
  console.error(`verify-temporal-sdk-pins: ${reason}`);
  process.exit(1);
}

function collectDeps(pkg) {
  const sections = ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"];
  /** @type {Map<string, { version: string, section: string }>} */
  const found = new Map();
  for (const section of sections) {
    const block = pkg[section];
    if (!block || typeof block !== "object") continue;
    for (const [name, version] of Object.entries(block)) {
      if (name === FORBIDDEN_META || name.startsWith("@temporalio/")) {
        if (found.has(name)) {
          fail(`duplicate declaration of ${name} across dependency sections`);
        }
        found.set(name, { version: String(version), section });
      }
    }
  }
  return found;
}

function isExactSemver(spec) {
  return EXACT_SEMVER.test(spec);
}

/**
 * Detect duplicate object keys that JSON.parse silently collapses.
 * Walks the text and tracks keys per object depth+parent path.
 */
function assertNoDuplicateJsonKeys(raw, fileLabel) {
  /** @type {Map<string, number>} */
  const counts = new Map();
  /** @type {Array<{ keys: Set<string>, lastKey: string | null }>} */
  const stack = [];
  let inString = false;
  let escape = false;
  /** @type {"key" | "value" | null} */
  let expect = null;
  let pendingKey = null;
  let collectingKey = false;
  let keyChars = "";

  const recordKey = (key) => {
    const path =
      stack.map((frame) => frame.lastKey ?? "").join(".") + (stack.length ? "." : "") + key;
    const full = path || key;
    counts.set(full, (counts.get(full) ?? 0) + 1);
    const top = stack[stack.length - 1];
    if (top) {
      if (top.keys.has(key)) {
        fail(`${fileLabel}: duplicate JSON key "${key}" at path "${full}"`);
      }
      top.keys.add(key);
      top.lastKey = key;
    }
  };

  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (inString) {
      if (escape) {
        escape = false;
        if (collectingKey) keyChars += ch;
        continue;
      }
      if (ch === "\\") {
        escape = true;
        if (collectingKey) keyChars += ch;
        continue;
      }
      if (ch === '"') {
        inString = false;
        if (collectingKey) {
          pendingKey = keyChars;
          collectingKey = false;
          keyChars = "";
        }
        continue;
      }
      if (collectingKey) keyChars += ch;
      continue;
    }

    if (ch === '"') {
      inString = true;
      if (expect === "key") {
        collectingKey = true;
        keyChars = "";
      }
      continue;
    }
    if (/\s/.test(ch)) continue;

    if (ch === "{") {
      stack.push({ keys: new Set(), lastKey: null });
      expect = "key";
      pendingKey = null;
      continue;
    }
    if (ch === "}") {
      stack.pop();
      expect = stack.length > 0 ? "key" : null;
      pendingKey = null;
      continue;
    }
    if (ch === "[") {
      expect = "value";
      continue;
    }
    if (ch === "]") {
      expect = stack.length > 0 ? "key" : null;
      continue;
    }
    if (ch === ":") {
      if (pendingKey !== null) {
        recordKey(pendingKey);
        pendingKey = null;
      }
      expect = "value";
      continue;
    }
    if (ch === ",") {
      expect = stack.length > 0 ? "key" : null;
      continue;
    }
  }

  for (const [full, count] of counts) {
    if (count > 1) {
      fail(`${fileLabel}: duplicate JSON key path "${full}" (${count} occurrences)`);
    }
  }
}

function main() {
  const packageJsonPath = path.resolve(__dirname, "..", "package.json");
  let raw;
  try {
    raw = fs.readFileSync(packageJsonPath, "utf8");
  } catch (err) {
    fail(`unable to read package.json: ${err.message}`);
  }

  assertNoDuplicateJsonKeys(raw, "package.json");

  let pkg;
  try {
    pkg = JSON.parse(raw);
  } catch (err) {
    fail(`package.json is not valid JSON: ${err.message}`);
  }

  const found = collectDeps(pkg);

  if (found.has(FORBIDDEN_META)) {
    fail(`forbidden meta-package "${FORBIDDEN_META}" must not be declared`);
  }

  for (const name of REQUIRED_PACKAGES) {
    if (!found.has(name)) {
      fail(`missing required package ${name}`);
    }
  }

  /** @type {string | undefined} */
  let pinnedVersion;
  for (const [name, { version, section }] of found) {
    if (name === FORBIDDEN_META) continue;

    if (!name.startsWith("@temporalio/")) continue;

    if (!isExactSemver(version)) {
      fail(
        `${name} in ${section} must be an exact semver pin; got "${version}" (ranges like ^, ~, >, *, latest are rejected)`,
      );
    }

    if (pinnedVersion === undefined) {
      pinnedVersion = version;
    } else if (version !== pinnedVersion) {
      fail(
        `mismatched @temporalio/* pins: expected all equal, but ${name} is "${version}" while others are "${pinnedVersion}"`,
      );
    }
  }

  if (pinnedVersion !== EXPECTED_VERSION) {
    fail(
      `TA002 requires @temporalio/* exact version ${EXPECTED_VERSION}; found "${pinnedVersion}"`,
    );
  }

  console.log(
    `verify-temporal-sdk-pins: ok — ${REQUIRED_PACKAGES.length} packages pinned at ${EXPECTED_VERSION}`,
  );
}

main();
