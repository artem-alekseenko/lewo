import type {
  PublishRemoteRevisionInput,
  RemotePublicationResult,
} from "../contracts/publication.js";
import { decodePublishRemoteRevisionInput } from "../decode/publication.js";
import { rethrowKnownBoundaryAsNonRetryable } from "../runtime/activity-failure.js";
import { requireTrustedPublicationActivityScope } from "./activity-context.js";
import type { PublicationService } from "./service.js";

export interface PublicationActivities {
  publishRemoteRevision: (input: unknown) => Promise<RemotePublicationResult>;
}

export function createPublicationActivities(
  service: PublicationService,
): PublicationActivities {
  return {
    async publishRemoteRevision(input: unknown): Promise<RemotePublicationResult> {
      try {
        const decoded: PublishRemoteRevisionInput =
          decodePublishRemoteRevisionInput(input);
        requireTrustedPublicationActivityScope({
          publishInput: decoded,
          configuredRepositoryKey:
            service.config.capabilities.repository.repositoryKey,
          configuredPublicationMode: service.config.publicationMode,
        });
        return await service.publishRemoteRevision(decoded);
      } catch (error) {
        rethrowKnownBoundaryAsNonRetryable(error);
      }
    },
  };
}
