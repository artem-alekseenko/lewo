import fs from "node:fs";
import {
  AuthorityPathError,
  resolveAuthorityFile,
} from "./paths.js";

/**
 * Same heading extraction semantics as scripts/verify-agent-policies.py:
 *   ^###\s+(RV-[A-Z]+-[0-9]{3})\s+[—-]\s+\S
 */
const RULE_HEADING_RE =
  /^###\s+(RV-[A-Z]+-[0-9]{3})\s+[—-]\s+\S/gm;

let cachedRuleIds: ReadonlySet<string> | undefined;

function extractRuleIds(markdown: string): string[] {
  const ids: string[] = [];
  for (const match of markdown.matchAll(RULE_HEADING_RE)) {
    const id = match[1];
    if (id !== undefined) {
      ids.push(id);
    }
  }
  return ids;
}

/**
 * Load known rule IDs from the committed `.agent` policy package.
 * Authority is policy-set.json + policy markdown headings — not a hand list.
 */
export function loadKnownRuleIds(): ReadonlySet<string> {
  if (cachedRuleIds !== undefined) {
    return cachedRuleIds;
  }
  let policySetPath: string;
  try {
    policySetPath = resolveAuthorityFile(".agent/policy-set.json");
  } catch (err) {
    if (err instanceof AuthorityPathError) {
      throw err;
    }
    throw new AuthorityPathError("authority file unavailable");
  }
  let policySet: { policies?: unknown };
  try {
    policySet = JSON.parse(fs.readFileSync(policySetPath, "utf8")) as {
      policies?: unknown;
    };
  } catch {
    throw new AuthorityPathError("authority file unavailable");
  }
  const policies = policySet.policies;
  if (!Array.isArray(policies) || policies.length === 0) {
    throw new AuthorityPathError("authority file unavailable");
  }
  const ids = new Set<string>();
  for (const policy of policies) {
    if (policy === null || typeof policy !== "object" || Array.isArray(policy)) {
      continue;
    }
    const relative = (policy as { path?: unknown }).path;
    if (typeof relative !== "string" || relative.length === 0) {
      continue;
    }
    // policy-set paths are repository-relative (e.g. ".agent/policies/foo.md").
    let absolute: string;
    try {
      absolute = resolveAuthorityFile(relative);
    } catch (err) {
      if (err instanceof AuthorityPathError) {
        throw err;
      }
      throw new AuthorityPathError("authority file unavailable");
    }
    const text = fs.readFileSync(absolute, "utf8");
    for (const ruleId of extractRuleIds(text)) {
      ids.add(ruleId);
    }
  }
  if (ids.size === 0) {
    throw new AuthorityPathError("authority file unavailable");
  }
  cachedRuleIds = ids;
  return ids;
}

/** Test-only: clear cached rule IDs between suite runs if needed. */
export function resetKnownRuleIdsCacheForTests(): void {
  cachedRuleIds = undefined;
}
