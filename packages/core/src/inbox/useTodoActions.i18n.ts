import { messages } from "../i18n/messages";

export const todoActionsText = messages({
  en: {
    alreadyForever: "Already postponed forever.",
    alreadyMarked: "Already marked {state}.",
    alreadySent: "Already with the {main}: it was sent and is being looked into.",
    investigateFailed: "start the investigation of {id}",
    investigating: "{id} under investigation",
    mark: "Mark",
    markTitle: "Mark {id} {state}",
    reason: "Reason",
  },
  fr: {
    alreadyForever: "Déjà reportée pour toujours.",
    alreadyMarked: "Déjà marquée comme {state}.",
    alreadySent: "Déjà chez la {main}\u00a0: elle a été envoyée et est en cours d'examen.",
    investigateFailed: "lancer l'examen de {id}",
    investigating: "{id} en cours d'examen",
    mark: "Marquer",
    markTitle: "Marquer {id} comme {state}",
    reason: "Raison",
  },
});
