/**
 * Compile-time negative checks for nominal digest brands.
 * Verified by `tsc -p tsconfig.type-tests.json --noEmit`.
 */
import type {
  ActivityInputDigest,
  ArtifactDigest,
  AuthorizationDigest,
  EvidenceSetDigest,
} from "../../src/contracts/digests.js";

declare function onlyArtifactDigest(_value: ArtifactDigest): void;
declare function onlyAuthorizationDigest(_value: AuthorizationDigest): void;
declare function onlyEvidenceSetDigest(_value: EvidenceSetDigest): void;
declare function onlyActivityInputDigest(_value: ActivityInputDigest): void;

const plain = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

// @ts-expect-error plain string is not assignable to ArtifactDigest
onlyArtifactDigest(plain);

declare const artifact: ArtifactDigest;
declare const authorization: AuthorizationDigest;
declare const evidence: EvidenceSetDigest;
declare const activityInput: ActivityInputDigest;

// @ts-expect-error ArtifactDigest is not assignable to AuthorizationDigest
onlyAuthorizationDigest(artifact);

// @ts-expect-error AuthorizationDigest is not assignable to EvidenceSetDigest
onlyEvidenceSetDigest(authorization);

// @ts-expect-error EvidenceSetDigest is not assignable to ActivityInputDigest
onlyActivityInputDigest(evidence);

// @ts-expect-error ActivityInputDigest is not assignable to ArtifactDigest
onlyArtifactDigest(activityInput);
