import { messages } from "../i18n/messages";

export const replyTroubleText = messages({
  en: {
    alreadyAnswered: "{session}'s ask was already answered, so this reply was not sent.",
    alreadyDeclined: "{session}'s ask was already declined, so this reply was not sent.",
    cannotTake: "{session}'s ask could not take a reply just now, so this one was not sent.",
    failed: "The server failed while handling the reply",
    gone: "{session} is no longer waiting on this ask, so this reply was not sent.",
    kept: "Not sent; your answers are still here.",
    missing: "{session}'s ask no longer exists, so this reply was not sent.",
    noWord: "No word back; your answers are still here.",
    notDelivered: "Not delivered.",
    refused: "The server refused the reply.",
    refusedWhy: "The server refused the reply: {error}",
    signIn:
      "Your sign-in has expired or was refused. Sign in again, then reopen the ask: your answers wait in it.",
    unclear:
      "{why}, so it is unclear whether {session} got the reply. If the ask is still waiting, send again.",
    undelivered:
      "The server took the reply but could not pass it on to {session}, so {session}'s ask closed without an answer.",
    undeliveredWhy:
      "The server took the reply but could not pass it on to {session} ({error}), so {session}'s ask closed without an answer.",
    unreachable: "The server could not be reached",
    unreadable: "The server's response could not be read",
  },
  fr: {
    alreadyAnswered:
      "La question de {session} a déjà reçu une réponse, cette réponse n'a donc pas été envoyée.",
    alreadyDeclined:
      "La question de {session} a déjà été déclinée, cette réponse n'a donc pas été envoyée.",
    cannotTake:
      "La question de {session} ne pouvait pas recevoir de réponse pour l'instant, celle-ci n'a donc pas été envoyée.",
    failed: "Le serveur a échoué en traitant la réponse",
    gone: "{session} n'attend plus de réponse à cette question, cette réponse n'a donc pas été envoyée.",
    kept: "Non envoyée\u202f; vos réponses sont toujours là.",
    missing: "La question de {session} n'existe plus, cette réponse n'a donc pas été envoyée.",
    noWord: "Aucune nouvelle\u202f; vos réponses sont toujours là.",
    notDelivered: "Non remise.",
    refused: "Le serveur a refusé la réponse.",
    refusedWhy: "Le serveur a refusé la réponse\u00a0: {error}",
    signIn:
      "Votre connexion a expiré ou a été refusée. Reconnectez-vous, puis rouvrez la question\u00a0: vos réponses y sont conservées.",
    unclear:
      "{why}, on ne sait donc pas si {session} a reçu la réponse. Si la question attend toujours, renvoyez-la.",
    undelivered:
      "Le serveur a reçu la réponse mais n'a pas pu la transmettre à {session}, la question de {session} s'est donc close sans réponse.",
    undeliveredWhy:
      "Le serveur a reçu la réponse mais n'a pas pu la transmettre à {session} ({error}), la question de {session} s'est donc close sans réponse.",
    unreachable: "Le serveur est injoignable",
    unreadable: "La réponse du serveur n'a pas pu être lue",
  },
});
