import { messages } from "@overlord/core/i18n/messages";

export const questionsText = messages({
  en: {
    answer: "Answer",
    answerShort: "Answer: {short}",
    approve: "Approve",
    approveAndRun: "Approve and run",
    approveShort: "{approve}: {short}",
    asked: "asked ",
    deny: "Deny",
    denyShort: "Deny: {short}",
    didNotLand: "Your answer didn't land: {failure}",
    nothing: "Nothing waits on you.",
    questions: "Questions",
    waiting: "{count} {items} {count:waiting on you|waiting on you}",
  },
  fr: {
    answer: "Répondre",
    answerShort: "Répondre\u00a0: {short}",
    approve: "Approuver",
    approveAndRun: "Approuver et exécuter",
    approveShort: "{approve}\u00a0: {short}",
    asked: "posée ",
    deny: "Refuser",
    denyShort: "Refuser\u00a0: {short}",
    didNotLand: "Votre réponse n'est pas arrivée\u00a0: {failure}",
    nothing: "Rien ne vous attend.",
    questions: "Questions",
    waiting: "{count} {items} {count:vous attend|vous attendent}",
  },
});
