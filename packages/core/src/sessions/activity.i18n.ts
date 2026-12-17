import { messages } from "../i18n/messages";

export const activityText = messages({
  en: {
    asking: "Asking",
    askingDetail: "it waits for your answer to its form",
    idleDetail: "between turns",
    incident: "Provider incident",
    incidentDetail: "its model provider fails, omp retries",
    incidentRetries: "omp retries: {incident}",
    none: "No session",
    noneDetail: "no session works this {ticket} now",
    starting: "Starting",
    startingDetail: "its session is starting",
    stopped: "Stopped",
    stoppedDetail: "its session is not running",
    workingDetail: "in a turn",
  },
  fr: {
    asking: "Question",
    askingDetail: "elle attend votre réponse à son formulaire",
    idleDetail: "entre deux tours",
    incident: "Incident fournisseur",
    incidentDetail: "son fournisseur de modèle échoue, omp réessaie",
    incidentRetries: "omp réessaie\u00a0: {incident}",
    none: "Aucune session",
    noneDetail: "aucune session ne travaille sur cet élément ({ticket}) pour l'instant",
    starting: "Démarrage",
    startingDetail: "sa session démarre",
    stopped: "Arrêtée",
    stoppedDetail: "sa session ne tourne pas",
    workingDetail: "pendant un tour",
  },
});
