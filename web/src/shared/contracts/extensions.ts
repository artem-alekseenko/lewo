import type {
  ContractIssue,
  ContractParseResult,
  ExtensionCapabilitySupport,
  ExtensionClassification,
  ExtensionSection,
} from "./types";
import { parseOptionalExtensionSection } from "./validate";

function isSupportedTuple(
  extension: ExtensionSection,
  supported: readonly ExtensionCapabilitySupport[],
): boolean {
  return supported.some(
    (capability) =>
      capability.componentType === extension.componentType &&
      capability.versions.includes(extension.extensionVersion) &&
      capability.variants.includes(extension.variant),
  );
}

/**
 * Classify a raw extension section against client-supported extension tuples.
 *
 * Unsupported extensions are skippable only when the generated schema requires
 * `skippable: true`. No dynamic component lookup or executable fields are used.
 */
export function classifyExtensionSection(
  value: unknown,
  supported: readonly ExtensionCapabilitySupport[],
): ContractParseResult<ExtensionClassification> {
  const parsed = parseOptionalExtensionSection(value);
  if (!parsed.ok) {
    return parsed;
  }

  const extension = parsed.value;
  if (extension.skippable !== true) {
    return {
      ok: false,
      issues: [
        {
          path: "/skippable",
          message: "extension sections must declare skippable=true per generated schema",
        },
      ],
    };
  }

  if (isSupportedTuple(extension, supported)) {
    return { ok: true, value: { kind: "supported", extension } };
  }

  return {
    ok: true,
    value: {
      kind: "skipped_unsupported",
      extensionId: extension.extensionId,
      componentType: extension.componentType,
      extensionVersion: extension.extensionVersion,
      variant: extension.variant,
    },
  };
}

export type { ContractIssue };
