import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { DecodeError } from "../src/decode/errors.js";
import {
  decodeActivityInputDigest,
  decodeArtifactDigest,
  decodeAuthorizationDigest,
  decodeEvidenceSetDigest,
  decodeSnapshotContentDigest,
  decodeSourceBindingDigest,
  decodeTaskDefinitionDigest,
  decodeTaskPlanDigest,
} from "../src/decode/digests.js";

const VALID =
  "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

const decoders = [
  ["ArtifactDigest", decodeArtifactDigest],
  ["SnapshotContentDigest", decodeSnapshotContentDigest],
  ["AuthorizationDigest", decodeAuthorizationDigest],
  ["SourceBindingDigest", decodeSourceBindingDigest],
  ["EvidenceSetDigest", decodeEvidenceSetDigest],
  ["ActivityInputDigest", decodeActivityInputDigest],
  ["TaskDefinitionDigest", decodeTaskDefinitionDigest],
  ["TaskPlanDigest", decodeTaskPlanDigest],
] as const;

describe("digest runtime decoders", () => {
  for (const [name, decode] of decoders) {
    describe(name, () => {
      it("accepts valid lowercase 64-hex digest", () => {
        assert.equal(decode(VALID), VALID);
      });

      it("rejects uppercase hex", () => {
        assert.throws(
          () =>
            decode(
              "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            ),
          DecodeError,
        );
      });

      it("rejects short digest", () => {
        assert.throws(() => decode("sha256:aaaa"), DecodeError);
      });

      it("rejects long digest", () => {
        assert.throws(
          () =>
            decode(
              "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ),
          DecodeError,
        );
      });

      it("rejects non-hex", () => {
        assert.throws(
          () =>
            decode(
              "sha256:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            ),
          DecodeError,
        );
      });

      it("rejects missing prefix", () => {
        assert.throws(
          () =>
            decode(
              "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ),
          DecodeError,
        );
      });
    });
  }
});
