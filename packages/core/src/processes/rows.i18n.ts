import { messages } from "../i18n/messages";

export const processRowsText = messages({
  en: {
    estimated: "Estimated from the command",
    estimatedFailed:
      "Estimated from the command; measuring this repository's commands failed ({error})",
    estimatedPending:
      "Estimated from the command; this repository's commands are still being measured",
    fallbackWhy:
      "On fallback {model}: {reason}. Its own model {back} is untouched, and it goes back when that ends.",
    loadHeavy: "Heavy",
    loadLight: "Light",
    loadMedium: "Medium",
    loadNone: "None",
    stateQueued: "Queued",
    stateRunning: "Running",
    stateService: "Services",
    stateUntracked: "Uncounted",
  },
  fr: {
    estimated: "Estimé d'après la commande",
    estimatedFailed:
      "Estimé d'après la commande\u202f; la mesure des commandes de ce dépôt a échoué ({error})",
    estimatedPending:
      "Estimé d'après la commande\u202f; les commandes de ce dépôt sont encore en cours de mesure",
    fallbackWhy:
      "En repli sur {model}\u00a0: {reason}. Son propre modèle {back} reste intact, et il revient quand cela prend fin.",
    loadHeavy: "Lourde",
    loadLight: "Légère",
    loadMedium: "Moyenne",
    loadNone: "Aucune",
    stateQueued: "En attente",
    stateRunning: "En cours",
    stateService: "Services",
    stateUntracked: "Non comptés",
  },
});
