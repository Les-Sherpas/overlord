import { messages } from "@overlord/core/i18n/messages";

export const inboxFiltersText = messages({
  en: {
    filters: "Filters",
    moreFilters: "More filters",
    needsReply: "Needs reply",
    needsReplyOff:
      "Show only the Slack, Gmail, WhatsApp and iMessage messages waiting on your reply",
    needsReplyOn: "Showing the messages waiting on your reply: click for every {todo} again",
    reset: "Reset to default",
    showAll: "Show all",
  },
  fr: {
    filters: "Filtres",
    moreFilters: "Plus de filtres",
    needsReply: "À répondre",
    needsReplyOff:
      "Afficher uniquement les messages Slack, Gmail, WhatsApp et iMessage qui attendent votre réponse",
    needsReplyOn:
      "Affichage des messages qui attendent votre réponse\u00a0: cliquer pour revoir chaque {todo}",
    reset: "Rétablir les valeurs par défaut",
    showAll: "Tout afficher",
  },
});
