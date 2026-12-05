namespace Lewo.Release.V2;

@pattern("^[a-zA-Z0-9-]+/[a-zA-Z0-9_.-]+$")
scalar GitHubRepository extends string;

@minValue(1)
scalar PositiveId extends safeint;

@pattern("^[a-f0-9]{40}$")
scalar GitOid extends string;

@pattern("^[a-f0-9]{64}$")
scalar Sha256 extends string;

@pattern("^sha256:[a-f0-9]{64}$")
scalar OciDigest extends string;

@pattern("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
scalar UtcSecond extends string;

/**
 * Evidence produced by one successful candidate workflow attempt. All fields
 * are required. Reject unknown or duplicate fields. Verify freshness against
 * a trusted clock using scanned_at <= now < expires_at. The expiry is exactly
 * 24 hours after scanned_at.
 */
model CandidateManifest {
  schema_version: 2;
  repository: GitHubRepository;

  /** The three PR fields are all null for an exact-main recovery candidate. */
  pr_number: PositiveId | null;
  head_sha: GitOid | null;
  base_sha: GitOid | null;

  /** Source commit in the OCI revision label. */
  build_sha: GitOid;
  /** Full source tree of build_sha. */
  build_tree: GitOid;
  /** Commit of the trusted workflow. */
  workflow_sha: GitOid;
  /** Digest identifying the trusted release policy used during the scan. */
  policy_sha256: Sha256;
  run_id: PositiveId;
  run_attempt: PositiveId;
  scanned_at: UtcSecond;
  /** Exactly 24 hours after scanned_at. The endpoint is exclusive. */
  expires_at: UtcSecond;
  platform: "linux/amd64";
  target: "production";
  public_input_sha256: Sha256;
  /** Docker image ID of the locally scanned image, also its OCI config digest. */
  local_config_id: OciDigest;
  /** Registry manifest digest for pinning the image during deployment. */
  registry_manifest_digest: OciDigest;
  /** SHA-256 of the exact application image SBOM file bytes. */
  sbom_sha256: Sha256;
}

/**
 * SHA-256 preimage for public_input_sha256. Encode as compact UTF-8 JSON with
 * recursively sorted object keys, unescaped non-ASCII characters, and no BOM
 * or trailing newline. The result is lowercase hex with no prefix.
 *
 * Use the effective build args. Preserve Firebase values exactly and reject
 * missing or blank ones. Normalize omitted, null and empty document origin to
 * the empty string. Production rejects any other origin value. Include only
 * the listed inputs. Credentials and raw build inputs stay out of the manifest.
 *
 * Record the effective Buildx and BuildKit version strings. The Containerfile
 * pins the Dockerfile frontend and base images by digest. The Git tree binds
 * those pins, the toolchain file, and dependency lockfiles. Production builds
 * covered by this contract use those pins without overrides.
 */
model FingerprintInputs {
  schema_version: 2;
  platform: "linux/amd64";
  target: "production";
  build_args: ProductionBuildArgs;
  @minLength(1) buildx_version: string;
  @minLength(1) buildkit_version: string;
}

model ProductionBuildArgs {
  @minLength(1) VITE_FIREBASE_API_KEY: string;
  @minLength(1) VITE_FIREBASE_APP_ID: string;
  @minLength(1) VITE_FIREBASE_AUTH_DOMAIN: string;
  @minLength(1) VITE_FIREBASE_PROJECT_ID: string;
  VITE_LEWO_DOCUMENT_ORIGIN_CONTEXT: "";
}
