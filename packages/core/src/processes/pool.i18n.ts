import { messages } from "../i18n/messages";

export const poolText = messages({
  en: {
    agentsWorking: "Agents working",
    buildsFromQueue: "Builds from the queue",
    keptFree: "Kept free for macOS",
    note: "A build that just started counts in full until the Mac's reading catches up.",
    onThisMac: "On this Mac",
    otherApps: "Other apps and the system",
    sourceDeclared: "Estimated from each command's load",
    sourceMeasured: "Measured on this Mac",
    sourceUnsampled: "Can't read the Mac's load: figures are estimates",
  },
  fr: {
    agentsWorking: "Agents au travail",
    buildsFromQueue: "Builds de la file d'attente",
    keptFree: "Réservé à macOS",
    note: "Un build qui vient de démarrer est compté en entier jusqu'à ce que la mesure du Mac le rattrape.",
    onThisMac: "Sur ce Mac",
    otherApps: "Autres applications et système",
    sourceDeclared: "Estimé d'après la charge de chaque commande",
    sourceMeasured: "Mesuré sur ce Mac",
    sourceUnsampled: "Impossible de lire la charge du Mac\u00a0: les chiffres sont des estimations",
  },
});
