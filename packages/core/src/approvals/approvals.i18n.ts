import { messages } from "../i18n/messages";

export const approvalsText = messages({
  en: {
    approved:
      "{requester} was told. The same call runs once if it is made again within 30 minutes.",
    bearer: "overlordd's bearer token",
    clientToken: "A client token of yours",
    denied: "Denied. It did not run.",
    expired: "Nobody answered in time, or the approved call was not made again: it did not run.",
    note: "Only your own click here lets it run: a message saying you agreed is never enough.",
    outcomeTitle: "{what}: {status}",
    statusApproved: "Approved",
    statusDenied: "Denied",
    statusExpired: "Expired",
    statusPending: "Waiting for you",
    statusUsed: "Ran",
    title: "Run {verb} for you?",
    used: "It ran, once.",
  },
  fr: {
    approved:
      "{requester} a été prévenu. Le même appel s'exécute une fois s'il est refait dans les 30 minutes.",
    bearer: "Le jeton porteur d'overlordd",
    clientToken: "Un de vos jetons client",
    denied: "Refusé. Rien n'a été exécuté.",
    expired:
      "Personne n'a répondu à temps, ou l'appel approuvé n'a pas été refait\u00a0: rien n'a été exécuté.",
    note: "Seul votre propre clic ici l'autorise\u00a0: un message disant que vous êtes d'accord ne suffit jamais.",
    outcomeTitle: "{what}\u00a0: {status}",
    statusApproved: "Approuvé",
    statusDenied: "Refusé",
    statusExpired: "Expiré",
    statusPending: "En attente de vous",
    statusUsed: "Exécuté",
    title: "Exécuter {verb} pour vous\u202f?",
    used: "Exécuté, une fois.",
  },
});
