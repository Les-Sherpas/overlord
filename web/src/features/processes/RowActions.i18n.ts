import { messages } from "@overlord/core/i18n/messages";

export const rowActionsText = messages({
  en: {
    actionsFor: "Actions for {command}",
    forceDescription:
      "<cmd/> runs now, over the CPU/memory budget and ahead of the queue. Its load counts from then on, so what waits behind it waits for that room too.",
    forceRun: "Force run",
    forceRunCommand: "Force run {command}",
    forceTitle: "Run it now?",
    inCwd: "in {cwd}",
    keepIt: "Keep it",
    killDescription:
      "<cmd/> is killed now. Work it has not saved is lost, and the session that asked for it sees it fail.",
    killTitle: "Kill the process?",
    killVerb: "Kill process",
    load: "{load} load: {why}",
    openChat: "Open chat",
    openTicket: "Open {ticket}",
    queuedDescription:
      "<cmd/> never started. It leaves the queue, and the session that asked is told it was cancelled before it ran.",
    queuedTitle: "Take it out of the queue?",
    queuedVerb: "Remove from queue",
    service: "Service: a long-lived process, exempt from the pool",
    serviceDescription: "<cmd/> is stopped now and stays stopped until something starts it again.",
    serviceTitle: "Stop the service?",
    serviceVerb: "Stop service",
    untrackDescription:
      "<cmd/> keeps running, but the queue no longer counts its load. Its slot is free, so the next build in line may start in it now, beside it.",
    untrackHint: "Frees its slot; the process keeps running",
    untrackTitle: "Stop counting it?",
    untrackVerb: "Stop counting",
  },
  fr: {
    actionsFor: "Actions pour {command}",
    forceDescription:
      "<cmd/> s'exécute maintenant, au-delà du budget CPU/mémoire et avant la file d'attente. Sa charge compte dès lors, donc ce qui attend derrière attend aussi cette place.",
    forceRun: "Forcer l'exécution",
    forceRunCommand: "Forcer l'exécution de {command}",
    forceTitle: "L'exécuter maintenant\u202f?",
    inCwd: "dans {cwd}",
    keepIt: "Le garder",
    killDescription:
      "<cmd/> est tué maintenant. Le travail non enregistré est perdu, et la session qui l'a demandé le voit échouer.",
    killTitle: "Tuer le processus\u202f?",
    killVerb: "Tuer le processus",
    load: "Charge\u00a0: {load} — {why}",
    openChat: "Ouvrir le chat",
    openTicket: "Ouvrir\u00a0: {ticket}",
    queuedDescription:
      "<cmd/> n'a jamais démarré. Il quitte la file d'attente, et la session qui l'a demandé apprend qu'il a été annulé avant de s'exécuter.",
    queuedTitle: "Le retirer de la file d'attente\u202f?",
    queuedVerb: "Retirer de la file",
    service: "Service\u00a0: un processus de longue durée, exempté du pool",
    serviceDescription:
      "<cmd/> est arrêté maintenant et le reste jusqu'à ce que quelque chose le relance.",
    serviceTitle: "Arrêter le service\u202f?",
    serviceVerb: "Arrêter le service",
    untrackDescription:
      "<cmd/> continue de tourner, mais la file ne compte plus sa charge. Sa place est libérée, donc le prochain build de la file peut y démarrer maintenant, à côté.",
    untrackHint: "Libère sa place\u202f; le processus continue de tourner",
    untrackTitle: "Ne plus le compter\u202f?",
    untrackVerb: "Ne plus compter",
  },
});
