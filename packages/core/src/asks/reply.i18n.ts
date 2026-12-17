import { messages } from "../i18n/messages";

export const replyText = messages({
  en: {
    answered: "Answered {session}'s ask",
    closedUndelivered: "{session}'s ask closed without your reply reaching it.",
    closedUnknown:
      "{session}'s ask is no longer waiting; check {session}'s chat to see whether your reply arrived.",
    declined: "Declined {session}'s ask",
    declining: "Declining {session}'s ask…",
    sending: "Sending your answer to {session}…",
    settledElsewhere: "{session}'s ask was settled elsewhere, so there is nothing left to send.",
  },
  fr: {
    answered: "Question de {session} répondue",
    closedUndelivered: "La question de {session} s'est close sans que votre réponse lui parvienne.",
    closedUnknown:
      "La question de {session} n'attend plus de réponse\u202f; consultez la conversation de {session} pour voir si votre réponse est arrivée.",
    declined: "Question de {session} déclinée",
    declining: "Refus de la question de {session}…",
    sending: "Envoi de votre réponse à {session}…",
    settledElsewhere:
      "La question de {session} a été réglée ailleurs, il n'y a donc plus rien à envoyer.",
  },
});
