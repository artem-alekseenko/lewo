/**
 * Fail-closed validation for repository-relative plan locators (TA015).
 */

import { PLAN_MAX_LOCATOR_BYTES } from "./bounds.js";
import { failPlan } from "./errors.js";

/**
 * Per-segment character/byte ceiling for locator path components.
 * Justified as a defense-in-depth bound against pathological Git object-path
 * segments; the overall locator remains capped at {@link PLAN_MAX_LOCATOR_BYTES}
 * (512), which is reachable (e.g. three 128-byte segments + one 125-byte
 * segment plus separators = 512).
 */
export const PLAN_MAX_LOCATOR_SEGMENT_CHARS = 128;

const SAFE_SEGMENT = new RegExp(
  `^[A-Za-z0-9._-]{1,${PLAN_MAX_LOCATOR_SEGMENT_CHARS}}$`,
);

/**
 * Validate `sourcePlanLocator` as a repo-relative logical path.
 * Rejects absolute paths, `..`, empty/NUL, backslashes, `:` (rev:path injection),
 * and unsafe segments. Does not touch the filesystem (Git object path only).
 */
export function assertValidSourcePlanLocator(locator: string): void {
  if (typeof locator !== "string") {
    failPlan("invalid_plan_locator", "sourcePlanLocator must be a string");
  }
  if (locator.length === 0) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must be non-empty");
  }
  if (locator.includes("\0")) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must not contain NUL");
  }
  const byteLength = Buffer.byteLength(locator, "utf8");
  if (byteLength > PLAN_MAX_LOCATOR_BYTES) {
    failPlan(
      "plan_bounds_exceeded",
      "sourcePlanLocator exceeds maximum byte length",
    );
  }
  if (locator.startsWith("/") || locator.startsWith("\\")) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must be relative");
  }
  // Windows drive / UNC style
  if (/^[A-Za-z]:/.test(locator) || locator.startsWith("//")) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must be relative");
  }
  if (locator.includes("\\")) {
    failPlan(
      "invalid_plan_locator",
      "sourcePlanLocator must use forward-slash separators only",
    );
  }
  if (locator.includes(":")) {
    failPlan(
      "invalid_plan_locator",
      "sourcePlanLocator must not contain ':'",
    );
  }
  if (locator.startsWith("./") || locator.includes("/./") || locator.endsWith("/.")) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must not use '.' segments");
  }
  if (locator.endsWith("/")) {
    failPlan("invalid_plan_locator", "sourcePlanLocator must not end with '/'");
  }

  const segments = locator.split("/");
  if (segments.length === 0) {
    failPlan("invalid_plan_locator", "sourcePlanLocator has no path segments");
  }
  for (const segment of segments) {
    if (segment.length === 0) {
      failPlan("invalid_plan_locator", "sourcePlanLocator has empty segment");
    }
    if (segment === "." || segment === "..") {
      failPlan(
        "invalid_plan_locator",
        "sourcePlanLocator must not contain '.' or '..'",
      );
    }
    if (!SAFE_SEGMENT.test(segment)) {
      failPlan(
        "invalid_plan_locator",
        "sourcePlanLocator contains an unsafe path segment",
      );
    }
  }
}
