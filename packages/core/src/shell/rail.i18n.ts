import { messages } from "../i18n/messages";

export const railText = messages({
  en: {
    attention: "{n} {sessions} {n:needs|need} attention",
    browser: "Browser",
    memory: "Memory",
    messages: "Messages",
    notes: "Notes",
    processes: "Processes",
    rolesRunning:
      "scheduled runs in progress ({scout} {scans}, jobs), the {orchestrator} in a turn, {reviewers} reviewing",
    running: "{n} running",
    schedules: "Schedules",
    tip: "{words}: {what}",
  },
  fr: {
    attention: "{n} {sessions} {n:demande|demandent} votre attention",
    browser: "Navigateur",
    memory: "Mémoire",
    messages: "Messages",
    notes: "Notes",
    processes: "Processus",
    rolesRunning:
      "exécutions planifiées en cours ({scans} de {scout}, travaux), {orchestrator} en plein tour, {reviewers} en relecture",
    running: "{n} en cours",
    schedules: "Planifications",
    tip: "{words}\u00a0: {what}",
  },
});
