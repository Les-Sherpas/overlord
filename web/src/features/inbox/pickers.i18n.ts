import { messages } from "@overlord/core/i18n/messages";

export const pickersText = messages({
  en: {
    elsewhereAsk: "An agent set it: it is waiting on your answer.",
    elsewhereDelegating: "It was handed on: it follows the work done on it.",
    elsewhereError: "An agent set it when its work failed.",
    elsewherePostponed: "Postpone set it: it comes back when its time is up.",
    priority: "Priority",
    priorityOf: "Priority of {title}: {level}",
    set: "Set",
    setForAll: "Set for all",
    state: "State",
    stateOf: "State of {title}: {state}",
  },
  fr: {
    elsewhereAsk: "Un agent l'a défini\u00a0: elle attend votre réponse.",
    elsewhereDelegating: "Elle a été transmise\u00a0: elle suit le travail fait dessus.",
    elsewhereError: "Un agent l'a défini quand son travail a échoué.",
    elsewherePostponed: "Le report l'a défini\u00a0: elle revient une fois le délai écoulé.",
    priority: "Priorité",
    priorityOf: "Priorité de {title}\u00a0: {level}",
    set: "Définir",
    setForAll: "Définir pour toutes",
    state: "État",
    stateOf: "État de {title}\u00a0: {state}",
  },
});
