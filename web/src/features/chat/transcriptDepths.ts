import { createTranscriptDepths } from "@overlord/core/chat/transcriptDepth";
import { tabStore } from "@/features/notify/notify";

/** How far back each chat's history was loaded, for this tab and across its reloads (`@overlord/core/chat/transcriptDepth`). */
export const transcriptDepths = createTranscriptDepths(tabStore);
