/**
 * Event History safety validation (FR-ORCH-019 / FR-ORCH-035).
 *
 * Inspects raw history text where relevant and every Temporal Payload after
 * strict Base64 decoding (and UTF-8 / JSON decode for explicitly supported
 * inspectable encodings). Used by fixture generation (before write) and
 * `test:replay` (committed fixtures).
 *
 * Fail-closed: inability to prove payload inspectability rejects the fixture.
 */

export interface EventHistorySafetyViolation {
  path: string;
  reason: string;
  excerpt: string;
}

export interface EventHistorySafetyResult {
  ok: boolean;
  violations: EventHistorySafetyViolation[];
}

const FORBIDDEN_KEY_PATTERNS: readonly { reason: string; pattern: RegExp }[] = [
  { reason: "task-token-key", pattern: /^task[_-]?token$/i },
  { reason: "password-key", pattern: /^password$/i },
  { reason: "secret-key", pattern: /^secret$/i },
  { reason: "api-key-key", pattern: /^api[_-]?key$/i },
  { reason: "credential-key", pattern: /^credentials?$/i },
  { reason: "prompt-key", pattern: /^prompts?$/i },
  {
    reason: "raw-artifact-bytes-key",
    pattern: /^(artifactBytes|rawArtifactBytes|fileBytes|fileContents)$/i,
  },
];

const FORBIDDEN_TEXT_PATTERNS: readonly { reason: string; pattern: RegExp }[] = [
  {
    reason: "private-key-pem",
    pattern: /-----BEGIN [A-Z ]+PRIVATE KEY-----/,
  },
  { reason: "task-token-text", pattern: /task[_-]?token/i },
  { reason: "password-field-text", pattern: /"password"\s*:/i },
  { reason: "secret-field-text", pattern: /"secret"\s*:/i },
  { reason: "api-key-field-text", pattern: /"api[_-]?key"\s*:/i },
  { reason: "credential-field-text", pattern: /"credentials?"\s*:/i },
  { reason: "prompt-field-text", pattern: /"prompts?"\s*:/i },
  { reason: "unix-home-path", pattern: /\/home\/[A-Za-z0-9._-]+\// },
  { reason: "macos-home-path", pattern: /\/Users\/[A-Za-z0-9._-]+\// },
  {
    reason: "raw-artifact-bytes-field-text",
    pattern:
      /"(artifactBytes|rawArtifactBytes|fileBytes|fileContents)"\s*:/i,
  },
];

/**
 * Encodings for which this validator implements a real content inspection path.
 * Any other encoding (encrypted, compressed, custom, binary/*, …) is rejected.
 */
const SUPPORTED_INSPECTABLE_ENCODINGS = new Set([
  "json/plain",
  "json/protobuf",
  "text/plain",
]);

/** Expected WorkflowExecutionStarted input encoding for policy extraction. */
export const WORKFLOW_STARTED_INPUT_ENCODING = "json/plain";

/**
 * Canonical Base64 (standard alphabet + required padding). Empty string is
 * valid and decodes to zero bytes.
 */
const CANONICAL_BASE64 =
  /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;

const utf8FatalDecoder = new TextDecoder("utf-8", { fatal: true });

function excerptOf(text: string, max = 80): string {
  const compact = text.replace(/\s+/g, " ").trim();
  if (compact.length <= max) {
    return compact;
  }
  return `${compact.slice(0, max)}…`;
}

function pushViolation(
  violations: EventHistorySafetyViolation[],
  path: string,
  reason: string,
  text: string,
): void {
  violations.push({ path, reason, excerpt: excerptOf(text) });
}

function scanText(
  violations: EventHistorySafetyViolation[],
  path: string,
  text: string,
): void {
  for (const { reason, pattern } of FORBIDDEN_TEXT_PATTERNS) {
    if (pattern.test(text)) {
      pushViolation(violations, path, reason, text);
    }
  }
}

function scanKey(
  violations: EventHistorySafetyViolation[],
  path: string,
  key: string,
): void {
  for (const { reason, pattern } of FORBIDDEN_KEY_PATTERNS) {
    if (pattern.test(key)) {
      pushViolation(violations, path, reason, key);
    }
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Temporal Payload shape in proto3 JSON / CLI history export:
 * `{ metadata?: { encoding?: base64 }, data?: base64 }`.
 */
export function isTemporalPayload(value: unknown): boolean {
  if (!isRecord(value)) {
    return false;
  }
  const keys = Object.keys(value);
  if (keys.length === 0 || keys.length > 3) {
    return false;
  }
  for (const key of keys) {
    if (key !== "metadata" && key !== "data" && key !== "metadataEncoding") {
      return false;
    }
  }
  if ("data" in value && value.data !== undefined && typeof value.data !== "string") {
    return false;
  }
  if (
    "metadata" in value &&
    value.metadata !== undefined &&
    !isRecord(value.metadata)
  ) {
    return false;
  }
  return "data" in value || "metadata" in value;
}

/**
 * Strict canonical Base64 decode. Rejects malformed / non-canonical input
 * instead of relying on Node's permissive `Buffer.from(..., "base64")`.
 */
export function decodeStrictBase64(value: string): Buffer | undefined {
  if (!CANONICAL_BASE64.test(value)) {
    return undefined;
  }
  const buf = Buffer.from(value, "base64");
  // Round-trip equality catches permissive decoder edge cases.
  if (buf.toString("base64") !== value) {
    return undefined;
  }
  return buf;
}

function decodeUtf8Strict(bytes: Buffer): string | undefined {
  try {
    return utf8FatalDecoder.decode(bytes);
  } catch {
    return undefined;
  }
}

type EncodingResolution =
  | { ok: true; encoding: string }
  | { ok: false; reason: string; detail: string };

function resolveInspectableEncoding(metadata: unknown): EncodingResolution {
  if (!isRecord(metadata)) {
    return {
      ok: false,
      reason: "payload-encoding-missing",
      detail: "metadata missing",
    };
  }
  if (!("encoding" in metadata) || metadata.encoding === undefined) {
    return {
      ok: false,
      reason: "payload-encoding-missing",
      detail: "encoding missing",
    };
  }
  if (typeof metadata.encoding !== "string" || metadata.encoding.length === 0) {
    return {
      ok: false,
      reason: "payload-encoding-missing",
      detail: "encoding not a non-empty string",
    };
  }
  const encBytes = decodeStrictBase64(metadata.encoding);
  if (!encBytes) {
    return {
      ok: false,
      reason: "payload-encoding-malformed-base64",
      detail: metadata.encoding,
    };
  }
  const encoding = decodeUtf8Strict(encBytes);
  if (encoding === undefined) {
    return {
      ok: false,
      reason: "payload-encoding-malformed-utf8",
      detail: metadata.encoding,
    };
  }
  if (encoding.length === 0 || /[\u0000-\u001F\u007F]/.test(encoding)) {
    return {
      ok: false,
      reason: "payload-encoding-invalid",
      detail: excerptOf(encoding),
    };
  }
  if (!SUPPORTED_INSPECTABLE_ENCODINGS.has(encoding)) {
    return {
      ok: false,
      reason: "payload-encoding-unsupported",
      detail: encoding,
    };
  }
  return { ok: true, encoding };
}

function inspectPayloadData(
  violations: EventHistorySafetyViolation[],
  path: string,
  encoding: string,
  data: string,
): void {
  const bytes = decodeStrictBase64(data);
  if (!bytes) {
    pushViolation(violations, `${path}.data`, "payload-data-malformed-base64", data);
    return;
  }

  const asUtf8 = decodeUtf8Strict(bytes);
  if (asUtf8 === undefined) {
    pushViolation(
      violations,
      `${path}.data`,
      "payload-data-malformed-utf8",
      data,
    );
    return;
  }

  scanText(violations, `${path}.data(decoded)`, asUtf8);

  if (encoding.startsWith("json/")) {
    try {
      const parsed: unknown = JSON.parse(asUtf8);
      walkValue(violations, `${path}.data(json)`, parsed);
    } catch (error) {
      pushViolation(
        violations,
        `${path}.data`,
        "payload-data-invalid-json",
        error instanceof Error ? error.message : String(error),
      );
    }
    return;
  }

  // text/plain: UTF-8 scan above is the inspection path.
}

function inspectTemporalPayload(
  violations: EventHistorySafetyViolation[],
  path: string,
  payload: Record<string, unknown>,
): void {
  const encodingResult = resolveInspectableEncoding(payload.metadata);
  if (!encodingResult.ok) {
    pushViolation(
      violations,
      `${path}.metadata.encoding`,
      encodingResult.reason,
      encodingResult.detail,
    );
    // Still reject opaque/malformed data when present — do not claim safety.
    if (typeof payload.data === "string") {
      if (decodeStrictBase64(payload.data) === undefined) {
        pushViolation(
          violations,
          `${path}.data`,
          "payload-data-malformed-base64",
          payload.data,
        );
      }
    }
    return;
  }

  if ("data" in payload) {
    if (typeof payload.data !== "string") {
      pushViolation(
        violations,
        `${path}.data`,
        "payload-data-not-string",
        String(payload.data),
      );
    } else {
      inspectPayloadData(
        violations,
        path,
        encodingResult.encoding,
        payload.data,
      );
    }
  }

  if (payload.metadata !== undefined) {
    // Scan metadata keys/values as raw history text (encoding Base64 remains
    // opaque here; semantic inspectability was enforced above).
    walkValue(violations, `${path}.metadata`, payload.metadata);
  }
}

function walkValue(
  violations: EventHistorySafetyViolation[],
  path: string,
  value: unknown,
): void {
  if (typeof value === "string") {
    // Raw history strings (identities, queue names, …) and decoded payload
    // strings. Payload `data` is not walked as opaque Base64 — handled via
    // isTemporalPayload → inspectTemporalPayload.
    scanText(violations, path, value);
    return;
  }
  if (typeof value === "number" || typeof value === "boolean" || value === null) {
    return;
  }
  if (Array.isArray(value)) {
    value.forEach((item, index) => {
      walkValue(violations, `${path}[${index}]`, item);
    });
    return;
  }
  if (!isRecord(value)) {
    return;
  }

  if (isTemporalPayload(value)) {
    inspectTemporalPayload(violations, path, value);
    return;
  }

  for (const [key, child] of Object.entries(value)) {
    const childPath = path.length === 0 ? key : `${path}.${key}`;
    scanKey(violations, childPath, key);
    walkValue(violations, childPath, child);
  }
}

/**
 * Validate an Event History value (parsed JSON object or equivalent).
 */
export function validateEventHistorySafety(
  history: unknown,
): EventHistorySafetyResult {
  const violations: EventHistorySafetyViolation[] = [];
  walkValue(violations, "$", history);
  return { ok: violations.length === 0, violations };
}

/**
 * Parse JSON text then validate. Also scans the raw JSON text for patterns that
 * appear outside payload `data` (metadata, attribute field names, etc.).
 */
export function validateEventHistoryJson(
  rawJson: string,
): EventHistorySafetyResult {
  const violations: EventHistorySafetyViolation[] = [];
  scanText(violations, "$raw", rawJson);

  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson) as unknown;
  } catch (error) {
    pushViolation(
      violations,
      "$raw",
      "invalid-json",
      error instanceof Error ? error.message : String(error),
    );
    return { ok: false, violations };
  }

  const nested = validateEventHistorySafety(parsed);
  // Deduplicate identical path+reason pairs from raw + structured scans.
  const seen = new Set(
    violations.map((v) => `${v.path}|${v.reason}|${v.excerpt}`),
  );
  for (const violation of nested.violations) {
    const key = `${violation.path}|${violation.reason}|${violation.excerpt}`;
    if (!seen.has(key)) {
      violations.push(violation);
      seen.add(key);
    }
  }
  return { ok: violations.length === 0, violations };
}

export function formatEventHistorySafetyViolations(
  violations: readonly EventHistorySafetyViolation[],
): string {
  return violations
    .map((v) => `${v.path}: ${v.reason} (${v.excerpt})`)
    .join("; ");
}

export function assertEventHistorySafe(
  historyOrJson: unknown,
  label = "event history",
): void {
  const result =
    typeof historyOrJson === "string"
      ? validateEventHistoryJson(historyOrJson)
      : validateEventHistorySafety(historyOrJson);
  if (!result.ok) {
    throw new Error(
      `${label} failed Event History safety validation: ${formatEventHistorySafetyViolations(result.violations)}`,
    );
  }
}

function workflowExecutionStartedAttributes(
  history: unknown,
): Record<string, unknown> | undefined {
  if (!isRecord(history) || !Array.isArray(history.events)) {
    return undefined;
  }
  for (const event of history.events) {
    if (!isRecord(event)) {
      continue;
    }
    if (event.eventType !== "EVENT_TYPE_WORKFLOW_EXECUTION_STARTED") {
      continue;
    }
    const attrs = event.workflowExecutionStartedEventAttributes;
    if (isRecord(attrs)) {
      return attrs;
    }
  }
  return undefined;
}

/** Workflow ID recorded on WorkflowExecutionStarted (CLI / proto3 JSON export). */
export function extractWorkflowIdFromHistory(history: unknown): string {
  const attrs = workflowExecutionStartedAttributes(history);
  const workflowId = attrs?.workflowId;
  if (typeof workflowId !== "string" || workflowId.length === 0) {
    throw new Error(
      "Event History missing workflowExecutionStartedEventAttributes.workflowId",
    );
  }
  return workflowId;
}

/**
 * Decode the first WorkflowExecutionStarted input payload (`json/plain` only).
 * Missing / malformed / unsupported encoding throws (no fail-open default).
 */
export function extractWorkflowExecutionStartedInput(
  history: unknown,
): unknown {
  const attrs = workflowExecutionStartedAttributes(history);
  if (!attrs) {
    throw new Error("Event History missing WorkflowExecutionStarted event");
  }
  const input = attrs.input;
  if (!isRecord(input) || !Array.isArray(input.payloads) || input.payloads.length === 0) {
    throw new Error("WorkflowExecutionStarted input payloads missing");
  }
  const payload = input.payloads[0];
  if (!isTemporalPayload(payload) || !isRecord(payload)) {
    throw new Error("WorkflowExecutionStarted input payload has unexpected shape");
  }
  if (typeof payload.data !== "string") {
    throw new Error("WorkflowExecutionStarted input payload data missing");
  }

  const encodingResult = resolveInspectableEncoding(payload.metadata);
  if (!encodingResult.ok) {
    throw new Error(
      `WorkflowExecutionStarted input encoding invalid: ${encodingResult.reason} (${encodingResult.detail})`,
    );
  }
  if (encodingResult.encoding !== WORKFLOW_STARTED_INPUT_ENCODING) {
    throw new Error(
      `WorkflowExecutionStarted input encoding unsupported for decode: expected ${WORKFLOW_STARTED_INPUT_ENCODING} got ${encodingResult.encoding}`,
    );
  }

  const bytes = decodeStrictBase64(payload.data);
  if (!bytes) {
    throw new Error(
      "WorkflowExecutionStarted input payload data is not canonical Base64",
    );
  }
  const text = decodeUtf8Strict(bytes);
  if (text === undefined) {
    throw new Error(
      "WorkflowExecutionStarted input payload data is not valid UTF-8",
    );
  }
  return JSON.parse(text) as unknown;
}
