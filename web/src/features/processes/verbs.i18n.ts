import { messages } from "@overlord/core/i18n/messages";

export const processVerbsText = messages({
  en: {
    area: "Processes",
    cancelFailed: "Couldn't stop it",
    forceFailed: "Couldn't run it",
    killed: "Killed",
    removed: "Removed from queue",
    running: "Running",
    stoppedService: "Stopped service",
    untracked: "Stopped counting",
    untrackFailed: "Couldn't stop counting it",
  },
  fr: {
    area: "Processus",
    cancelFailed: "Impossible de l'arrêter",
    forceFailed: "Impossible de l'exécuter",
    killed: "Tué",
    removed: "Retiré de la file",
    running: "En cours",
    stoppedService: "Service arrêté",
    untracked: "N'est plus compté",
    untrackFailed: "Impossible de ne plus le compter",
  },
});
