import { messages } from "../i18n/messages";

export const alertsText = messages({
  en: {
    hasNoRecord: "{name} has no record",
    incidentWhy: "the model's provider keeps failing its requests, so it can't work",
    itsModel: "its model",
    restart: "restart {names}",
    retired: "its sessions row is retired",
    deleted: "its sessions row was deleted",
    stopped: "stopped",
    stoppedShort: "{names} stopped",
    stoppedWhy:
      "{reason}, so {n:it takes no work and answers no messages|they take no work and answer no messages}",
    stuck: "{name} stuck",
    stuckOn: "{stuck} {model}",
    switchModel: "switch {name}'s model",
    unrecordedWhat: "{name} runs with no session record",
    unrecordedWhy: "{reason}, so it can do nothing: every call it makes is refused",
  },
  fr: {
    hasNoRecord: "{name} n'a pas d'enregistrement",
    incidentWhy:
      "le fournisseur du modèle fait échouer ses requêtes à répétition, elle ne peut donc pas travailler",
    itsModel: "son modèle",
    restart: "relancer {names}",
    retired: "sa ligne de sessions est retirée",
    deleted: "sa ligne de sessions a été supprimée",
    stopped: "arrêtée",
    stoppedShort: "Arrêt de {names}",
    stoppedWhy:
      "{reason}, {n:elle ne prend donc plus de travail ni ne répond aux messages|elles ne prennent donc plus de travail ni ne répondent aux messages}",
    stuck: "{name} bloquée",
    stuckOn: "{stuck} {model}",
    switchModel: "changer le modèle de {name}",
    unrecordedWhat: "{name} tourne sans enregistrement de session",
    unrecordedWhy: "{reason}, elle ne peut donc rien faire\u00a0: chacun de ses appels est refusé",
  },
});
