import { messages } from "../i18n/messages";

export const sessionRowsText = messages({
  en: {
    heldMark: "as of {ago}, before {by}",
    parked: "it parked",
    paused: "it paused",
    queued: "it was queued",
    sessionGone: "its session left",
    unassigned: "its session let it go",
  },
  fr: {
    heldMark: "relevé {ago}, avant {by}",
    parked: "qu'elle se mette en attente",
    paused: "qu'elle se mette en pause",
    queued: "qu'elle soit mise en file",
    sessionGone: "que sa session parte",
    unassigned: "que sa session la lâche",
  },
});
