import { messages } from "@overlord/core/i18n/messages";

export const routesText = messages({
  en: {
    noMainBody: "No {session} holds that role in this {workspace} yet.",
    noMainOpen: "Open {tickets}",
    noMainTitle: "No {mainSession} yet",
    resetDescription:
      "Removing this device's offline copy of Overlord, then opening it fresh from your Mac.",
    resetTitle: "Resetting Overlord",
  },
  fr: {
    noMainBody: "Aucune {session} ne tient ce rôle dans cet {workspace} pour l'instant.",
    noMainOpen: "Ouvrir {tickets}",
    noMainTitle: "Pas encore de {mainSession}",
    resetDescription:
      "Suppression de la copie hors ligne d'Overlord sur cet appareil, puis réouverture à neuf depuis votre Mac.",
    resetTitle: "Réinitialisation d'Overlord",
  },
});
