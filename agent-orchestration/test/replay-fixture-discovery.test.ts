import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import {
  assertRequiredReplayFixturesPresent,
  listCommittedReplayHistoryFilenames,
  REQUIRED_TA005_REPLAY_FIXTURES,
  REQUIRED_TA011_REPLAY_FIXTURES,
  REQUIRED_TA012_REPLAY_FIXTURES,
  REQUIRED_TA016_REPLAY_FIXTURES,
  REQUIRED_TA017_REPLAY_FIXTURES,
  REQUIRED_TA018_REPLAY_FIXTURES,
} from "./helpers/replay-fixtures.js";

const REQUIRED_ALL = [
  ...REQUIRED_TA005_REPLAY_FIXTURES,
  ...REQUIRED_TA011_REPLAY_FIXTURES,
  ...REQUIRED_TA012_REPLAY_FIXTURES,
  ...REQUIRED_TA016_REPLAY_FIXTURES,
  ...REQUIRED_TA017_REPLAY_FIXTURES,
  ...REQUIRED_TA018_REPLAY_FIXTURES,
] as const;

describe("replay fixture discovery (fail-closed)", () => {
  it("enumerates every *.history.json from the filesystem in sorted order", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-replay-discover-"));
    try {
      // Unsorted write order on purpose.
      fs.writeFileSync(path.join(dir, "z-extra.history.json"), "{}\n");
      fs.writeFileSync(path.join(dir, "a-first.history.json"), "{}\n");
      fs.writeFileSync(path.join(dir, "readme.txt"), "ignore\n");
      fs.writeFileSync(path.join(dir, "mid.history.json"), "{}\n");

      const discovered = listCommittedReplayHistoryFilenames(dir);
      assert.deepEqual(discovered, [
        "a-first.history.json",
        "mid.history.json",
        "z-extra.history.json",
      ]);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it("cannot silently omit an additional committed history from the replay set", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-replay-extra-"));
    try {
      for (const name of REQUIRED_ALL) {
        fs.writeFileSync(path.join(dir, name), "{}\n");
      }
      const escapee = "unregistered-extra.history.json";
      fs.writeFileSync(path.join(dir, escapee), "{}\n");

      const discovered = listCommittedReplayHistoryFilenames(dir);
      assertRequiredReplayFixturesPresent(discovered);
      assert.ok(
        discovered.includes(escapee),
        "additional *.history.json must be discovered so test:replay cannot stay green while omitting it",
      );
      assert.equal(discovered.length, REQUIRED_ALL.length + 1);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  it("requires the TA005+TA011+TA012+TA016+TA017+TA018 minimum fixture population", () => {
    assert.throws(
      () => assertRequiredReplayFixturesPresent(["only-one.history.json"]),
      /missing required fixture/,
    );
  });
});
