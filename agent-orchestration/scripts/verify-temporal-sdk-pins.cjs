#!/usr/bin/env node
"use strict";

const fs = require("node:fs");
const path = require("node:path");

const EXPECTED_VERSION = "1.21.1";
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

function main() {
  const packageJsonPath = path.resolve(__dirname, "..", "package.json");
  let raw;
  try {
    raw = fs.readFileSync(packageJsonPath, "utf8");
  } catch (err) {
    fail(`unable to read package.json: ${err.message}`);
  }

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
