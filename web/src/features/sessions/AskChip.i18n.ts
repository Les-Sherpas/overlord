import { messages } from "@overlord/core/i18n/messages";

export const askChipText = messages({
  en: {
    asksYou: "Asks you",
    asksYouCount: "Asks you · {n}",
    label: "Asks you: answer {session}'s ask",
    labelOldest: "Asks you: answer {session}'s oldest ask ({n})",
  },
  fr: {
    asksYou: "Vous demande",
    asksYouCount: "Vous demande · {n}",
    label: "Vous demande\u00a0: répondre à la question de {session}",
    labelOldest: "Vous demande\u00a0: répondre à la plus ancienne question de {session} ({n})",
  },
});
