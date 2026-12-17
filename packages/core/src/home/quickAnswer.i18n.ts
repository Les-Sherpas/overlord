import { messages } from "../i18n/messages";

export const quickAnswerText = messages({
  en: {
    answered: "Answered {session}: {choice}",
    refused: "Couldn't send “{choice}”.",
    refusedBecause: "Couldn't send “{choice}”: {reason}",
    sending: "Sending “{choice}” to {session}…",
  },
  fr: {
    answered: "Réponse envoyée à {session}\u00a0: {choice}",
    refused: "Impossible d'envoyer «\u202f{choice}\u202f».",
    refusedBecause: "Impossible d'envoyer «\u202f{choice}\u202f»\u00a0: {reason}",
    sending: "Envoi de «\u202f{choice}\u202f» à {session}…",
  },
});
