import { loadSecureSecretFile } from "./secret-files.js";
import { failPublication } from "./errors.js";
import { buildPublicationPullRequestMetadata } from "../pure/publication-pr-metadata.js";
import type { TaskPlanDigest } from "../contracts/digests.js";
import type { TreeRevision } from "../contracts/identifiers.js";
import type { PublicationDisposition } from "../contracts/publication.js";

export interface GithubPullRequestView {
  number: number;
  url: string;
  state: "open" | "closed" | "merged" | "unknown";
  headRef: string;
  baseRef: string;
  headSha: string;
}

export interface GithubAdapterDeps {
  apiBaseUrl: string;
  owner: string;
  repo: string;
  tokenPath: string;
  /**
   * Test-only injectable fetch. Production uses global fetch.
   */
  fetchImpl?: typeof fetch;
}

const TREE_REVISION_PATTERN = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;

function isExactTreeRevision(value: string): boolean {
  return TREE_REVISION_PATTERN.test(value);
}

function authorizationHeader(tokenPath: string): string {
  const bytes = loadSecureSecretFile(
    tokenPath,
    "LEWO_PUBLICATION_GITHUB_TOKEN_PATH",
    "token",
  );
  const token = bytes.toString("utf8").trim();
  if (token.length === 0) {
    failPublication(
      "publication_authentication_failed",
      "GitHub token file empty after trim",
    );
  }
  // Never log or return the token.
  return `Bearer ${token}`;
}

function mapHttpStatus(status: number): never {
  if (status === 401 || status === 403) {
    failPublication(
      "publication_authentication_failed",
      "GitHub authentication failed",
    );
  }
  if (status === 404) {
    failPublication(
      "publication_remote_unavailable",
      "GitHub repository unavailable",
    );
  }
  if (status >= 500) {
    failPublication(
      "publication_remote_unavailable",
      "GitHub provider unavailable",
    );
  }
  failPublication(
    "publication_failed_technical",
    "GitHub request failed",
  );
}

async function githubJson(
  deps: GithubAdapterDeps,
  method: string,
  pathAndQuery: string,
  body?: unknown,
): Promise<{ status: number; json: unknown }> {
  const fetchImpl = deps.fetchImpl ?? fetch;
  const url = `${deps.apiBaseUrl.replace(/\/$/, "")}${pathAndQuery}`;
  let response: Response;
  try {
    const init: RequestInit = {
      method,
      headers: {
        Accept: "application/vnd.github+json",
        Authorization: authorizationHeader(deps.tokenPath),
        "Content-Type": "application/json",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "lewo-agent-publisher",
      },
    };
    if (body !== undefined) {
      init.body = JSON.stringify(body);
    }
    response = await fetchImpl(url, init);
  } catch {
    failPublication(
      "publication_remote_unavailable",
      "GitHub transport failed",
    );
  }

  let json: unknown = null;
  const text = await response.text();
  if (text.length > 0) {
    try {
      json = JSON.parse(text);
    } catch {
      // Never persist raw body; treat unparseable as technical/ambiguous.
      if (!response.ok) {
        mapHttpStatus(response.status);
      }
      failPublication(
        "publication_failed_technical",
        "GitHub response was not JSON",
      );
    }
  }
  return { status: response.status, json };
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, unknown>;
}

function parsePullRequest(raw: unknown): GithubPullRequestView | null {
  const obj = asRecord(raw);
  if (obj === null) {
    return null;
  }
  const number = obj.number;
  const htmlUrl = obj.html_url;
  const state = obj.state;
  const merged = obj.merged === true;
  const head = asRecord(obj.head);
  const base = asRecord(obj.base);
  if (
    typeof number !== "number" ||
    !Number.isSafeInteger(number) ||
    number < 1 ||
    typeof htmlUrl !== "string" ||
    htmlUrl.length === 0 ||
    head === null ||
    base === null ||
    typeof head.ref !== "string" ||
    typeof base.ref !== "string"
  ) {
    return null;
  }
  // Missing/non-string head.sha is treated as empty — never exact proof.
  if (
    "sha" in head &&
    head.sha !== undefined &&
    head.sha !== null &&
    typeof head.sha !== "string"
  ) {
    return null;
  }
  const headSha = typeof head.sha === "string" ? head.sha : "";
  let normalizedState: GithubPullRequestView["state"] = "unknown";
  if (merged || state === "merged") {
    normalizedState = "merged";
  } else if (state === "open") {
    normalizedState = "open";
  } else if (state === "closed") {
    normalizedState = "closed";
  }
  return {
    number,
    url: htmlUrl,
    state: normalizedState,
    headRef: `refs/heads/${head.ref}`,
    baseRef: `refs/heads/${base.ref}`,
    headSha,
  };
}

/**
 * True only when provider state proves the exact expected open PR revision.
 * Empty / missing / malformed SHA never counts as proof.
 */
export function provesExactExpectedPullRequestState(
  pr: GithubPullRequestView,
  expected: {
    headRef: string;
    baseRef: string;
    expectedHeadSha: string;
  },
): boolean {
  return (
    pr.state === "open" &&
    pr.headRef === expected.headRef &&
    pr.baseRef === expected.baseRef &&
    isExactTreeRevision(pr.headSha) &&
    pr.headSha === expected.expectedHeadSha
  );
}

/**
 * List PRs for head/base and classify create/recover/conflict.
 *
 * headRef/baseRef must be fully-qualified refs/heads/*; GitHub API uses
 * short branch names in queries.
 */
export async function findCompatiblePullRequests(input: {
  deps: GithubAdapterDeps;
  headRef: string;
  baseRef: string;
}): Promise<GithubPullRequestView[]> {
  const headBranch = input.headRef.replace(/^refs\/heads\//, "");
  const baseBranch = input.baseRef.replace(/^refs\/heads\//, "");
  const headQualified = `${input.deps.owner}:${headBranch}`;
  const { status, json } = await githubJson(
    input.deps,
    "GET",
    `/repos/${input.deps.owner}/${input.deps.repo}/pulls?state=all&head=${encodeURIComponent(headQualified)}&base=${encodeURIComponent(baseBranch)}&per_page=100`,
  );
  if (status === 200) {
    if (!Array.isArray(json)) {
      failPublication(
        "publication_pr_state_ambiguous",
        "GitHub PR list shape unexpected",
      );
    }
    const parsed: GithubPullRequestView[] = [];
    for (const item of json) {
      const pr = parsePullRequest(item);
      if (pr === null) {
        failPublication(
          "publication_pr_state_ambiguous",
          "GitHub PR list entry unparseable",
        );
      }
      parsed.push(pr);
    }
    return parsed;
  }
  mapHttpStatus(status);
}

function classifyOpenPullRequests(
  candidates: GithubPullRequestView[],
  expected: {
    headRef: string;
    baseRef: string;
    expectedHeadSha: string;
  },
): {
  openExact: GithubPullRequestView[];
  openIncompatible: GithubPullRequestView[];
} {
  const openExact = candidates.filter((pr) =>
    provesExactExpectedPullRequestState(pr, expected),
  );
  const openIncompatible = candidates.filter(
    (pr) =>
      pr.state === "open" &&
      !provesExactExpectedPullRequestState(pr, expected),
  );
  return { openExact, openIncompatible };
}

/**
 * Re-list provider state and require exactly one compatible open PR with
 * exact expected SHA. Used when POST-create does not prove head SHA.
 */
async function reobserveExactOpenPullRequest(input: {
  deps: GithubAdapterDeps;
  headRef: string;
  baseRef: string;
  expectedHeadSha: TreeRevision;
}): Promise<GithubPullRequestView> {
  const candidates = await findCompatiblePullRequests({
    deps: input.deps,
    headRef: input.headRef,
    baseRef: input.baseRef,
  });
  const expected = {
    headRef: input.headRef,
    baseRef: input.baseRef,
    expectedHeadSha: input.expectedHeadSha,
  };
  const { openExact, openIncompatible } = classifyOpenPullRequests(
    candidates,
    expected,
  );
  if (openIncompatible.length > 0) {
    failPublication(
      "publication_pr_conflict",
      "incompatible open pull request state after create",
    );
  }
  if (openExact.length > 1) {
    failPublication(
      "publication_pr_state_ambiguous",
      "multiple compatible open pull requests after create",
    );
  }
  if (openExact.length !== 1) {
    failPublication(
      "publication_pr_state_ambiguous",
      "created pull request exact head revision not proven",
    );
  }
  return openExact[0]!;
}

export interface CreateOrRecoverPullRequestInput {
  deps: GithubAdapterDeps;
  headRef: string;
  baseRef: string;
  expectedHeadSha: TreeRevision;
  planDigest: TaskPlanDigest;
  sourceDevelopmentRunWorkflowId: string;
  publicationRevision: TreeRevision;
  /**
   * Test-only: invoke after GitHub accepts create and exact expected state
   * is proven, before local success persistence (simulated by throwing).
   */
  afterCreateAccepted?: (pr: GithubPullRequestView) => void;
}

export interface CreateOrRecoverPullRequestResult {
  pullRequest: {
    provider: "github";
    number: number;
    url: string;
    headRef: string;
    baseRef: string;
    disposition: PublicationDisposition;
  };
}

/**
 * Idempotent GitHub PR create/recover after exact pushed head is proven.
 *
 * Never merges, reopens, closes, deletes branches, or changes base/head.
 * A successful result is returned only when provider state proves:
 * headRef, baseRef, headSha === expected, state === open.
 */
export async function createOrRecoverPullRequest(
  input: CreateOrRecoverPullRequestInput,
): Promise<CreateOrRecoverPullRequestResult> {
  const expected = {
    headRef: input.headRef,
    baseRef: input.baseRef,
    expectedHeadSha: input.expectedHeadSha,
  };
  const candidates = await findCompatiblePullRequests({
    deps: input.deps,
    headRef: input.headRef,
    baseRef: input.baseRef,
  });

  const { openExact, openIncompatible } = classifyOpenPullRequests(
    candidates,
    expected,
  );
  const closedOrMergedConflicting = candidates.filter(
    (pr) =>
      (pr.state === "closed" || pr.state === "merged") &&
      pr.headRef === input.headRef &&
      pr.baseRef === input.baseRef,
  );

  if (openIncompatible.length > 0) {
    failPublication(
      "publication_pr_conflict",
      "incompatible open pull request state",
    );
  }
  if (openExact.length > 1) {
    failPublication(
      "publication_pr_state_ambiguous",
      "multiple compatible open pull requests",
    );
  }
  if (openExact.length === 1) {
    const pr = openExact[0]!;
    return {
      pullRequest: {
        provider: "github",
        number: pr.number,
        url: pr.url,
        headRef: pr.headRef,
        baseRef: pr.baseRef,
        disposition: "recovered",
      },
    };
  }
  if (closedOrMergedConflicting.length > 0) {
    failPublication(
      "publication_pr_conflict",
      "closed or merged pull request conflicts with create",
    );
  }

  const metadata = buildPublicationPullRequestMetadata({
    planDigest: input.planDigest,
    sourceDevelopmentRunWorkflowId: input.sourceDevelopmentRunWorkflowId,
    publicationRevision: input.publicationRevision,
  });
  const headBranch = input.headRef.replace(/^refs\/heads\//, "");
  const baseBranch = input.baseRef.replace(/^refs\/heads\//, "");
  const { status, json } = await githubJson(
    input.deps,
    "POST",
    `/repos/${input.deps.owner}/${input.deps.repo}/pulls`,
    {
      title: metadata.title,
      body: metadata.body,
      head: headBranch,
      base: baseBranch,
    },
  );
  if (status !== 201 && status !== 200) {
    mapHttpStatus(status);
  }
  const created = parsePullRequest(json);
  if (
    created === null ||
    created.state !== "open" ||
    created.headRef !== input.headRef ||
    created.baseRef !== input.baseRef
  ) {
    failPublication(
      "publication_pr_state_ambiguous",
      "created pull request state unexpected",
    );
  }

  let proven: GithubPullRequestView;
  if (provesExactExpectedPullRequestState(created, expected)) {
    proven = created;
  } else if (
    isExactTreeRevision(created.headSha) &&
    created.headSha !== input.expectedHeadSha
  ) {
    // Valid but wrong SHA — conflict; do not silently accept or re-observe away.
    failPublication(
      "publication_pr_conflict",
      "created pull request head revision mismatch",
    );
  } else {
    // Empty / missing / malformed SHA: trusted re-observation required.
    proven = await reobserveExactOpenPullRequest({
      deps: input.deps,
      headRef: input.headRef,
      baseRef: input.baseRef,
      expectedHeadSha: input.expectedHeadSha,
    });
  }

  input.afterCreateAccepted?.(proven);

  return {
    pullRequest: {
      provider: "github",
      number: proven.number,
      url: proven.url,
      headRef: proven.headRef,
      baseRef: proven.baseRef,
      disposition: "created",
    },
  };
}
