import { messages } from "@overlord/core/i18n/messages";

export const ticketsPageText = messages({
  en: {
    band: "Open or closed",
    emptyDescription: "Ask the {main} in chat for what you want done.",
    emptyTitle: "No {tickets} yet",
    openChat: "Open the {main}'s chat",
    search: "/ search {tickets}",
    showPanel: "Show its panel",
  },
  fr: {
    band: "Ouvert ou fermé",
    emptyDescription: "Demandez dans le chat ce que vous voulez faire faire ({main}).",
    emptyTitle: "Aucun élément pour l'instant ({tickets})",
    openChat: "Ouvrir le chat\u00a0: {main}",
    search: "/ rechercher\u00a0: {tickets}",
    showPanel: "Afficher son panneau",
  },
});
