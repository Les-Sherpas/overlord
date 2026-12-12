import { createDraftStore } from "@overlord/core/chat/draft";
import { browserStore } from "@/lib/storage";

/** Every chat's unsent draft, for this visit and in localStorage across reloads (`@overlord/core/chat/draft`). */
export const composerDrafts = createDraftStore(browserStore);
