import { messages } from "../i18n/messages";

export const queueText = messages({
  en: {
    cpuShort: "{needs} {cores:core|cores}, {left} left",
    headWaited: "Next in line has waited {span}",
    heldRoomNext: "Held: next in line needs {short}",
    heldRoomPlace: "Held: #{position} in line needs {short}",
    heldUnreadNext: "Held: can't read the records of who asked for next in line",
    heldUnreadPlace: "Held: can't read the records of who asked for #{position} in line",
    memoryShort: "{needs} GiB of memory, {left} GiB left",
    noneRunning: "no process running",
    queued: "{n} queued",
    running: "{n} running",
    services: "{n:# service|# services}",
    uncounted: "{n:# uncounted|# uncounted}",
  },
  fr: {
    cpuShort: "{needs} {cores:cœur|cœurs}, il reste {left}",
    headWaited: "Le prochain de la file attend depuis {span}",
    heldRoomNext: "File bloquée\u00a0: le prochain de la file a besoin de {short}",
    heldRoomPlace: "File bloquée\u00a0: le n°{position} de la file a besoin de {short}",
    heldUnreadNext:
      "File bloquée\u00a0: impossible de lire les enregistrements de l'auteur de la demande en tête de file",
    heldUnreadPlace:
      "File bloquée\u00a0: impossible de lire les enregistrements de l'auteur de la demande n°{position} de la file",
    memoryShort: "{needs} Gio de mémoire, il reste {left} Gio",
    noneRunning: "aucun processus en cours",
    queued: "{n} en attente",
    running: "{n} en cours",
    services: "{n:# service|# services}",
    uncounted: "{n:# non compté|# non comptés}",
  },
});
