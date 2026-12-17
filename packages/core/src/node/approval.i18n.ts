import { messages } from "../i18n/messages";

export const nodeApprovalText = messages({
  en: {
    approved:
      "Sent to {node}. It runs this exact command, and only if the command's digest still matches.",
    approving: "Sending the approval to {node}.",
    cancelled:
      "It ran on {node} and its password prompt there was cancelled: what needed the password did not run.",
    denied: "Denied. It will not run.",
    note: "Runs on {node}. If it needs your password, you type it on {node} itself, never here: Overlord never asks for it or carries it.",
    refused:
      "{node} refused it: the request was not waiting there (it ran, the node restarted) or the command was not the one approved. It did not run on this answer.",
    sentUnconfirmed:
      "The run was sent to {node} but not confirmed: it may have run. Approve again to resend it; it runs at most once.",
    statusApproved: "Approved",
    statusApproving: "Sending",
    statusCancelled: "Password cancelled",
    statusDenied: "Denied",
    statusPending: "Waiting for you",
    statusRefused: "Refused by the node",
    titleDone: "Command on {node}",
    titleOpen: "Run a command on {node}?",
  },
  fr: {
    approved:
      "Envoyé à {node}. Il exécute exactement cette commande, et seulement si son empreinte correspond toujours.",
    approving: "Envoi de l'approbation à {node}.",
    cancelled:
      "Elle s'est exécutée sur {node} et sa demande de mot de passe y a été annulée\u00a0: ce qui exigeait le mot de passe ne s'est pas exécuté.",
    denied: "Refusé. Rien ne sera exécuté.",
    note: "S'exécute sur {node}. Si elle demande votre mot de passe, vous le saisissez sur {node} même, jamais ici\u00a0: Overlord ne le demande ni ne le transporte jamais.",
    refused:
      "{node} l'a refusée\u00a0: la demande n'y attendait plus (elle s'est exécutée, le nœud a redémarré) ou la commande n'était pas celle approuvée. Rien ne s'est exécuté suite à cette réponse.",
    sentUnconfirmed:
      "L'exécution a été envoyée à {node} sans confirmation\u00a0: elle a pu avoir lieu. Approuvez de nouveau pour la renvoyer\u202f; elle s'exécute au plus une fois.",
    statusApproved: "Approuvé",
    statusApproving: "Envoi en cours",
    statusCancelled: "Mot de passe annulé",
    statusDenied: "Refusé",
    statusPending: "En attente de vous",
    statusRefused: "Refusé par le nœud",
    titleDone: "Commande sur {node}",
    titleOpen: "Exécuter une commande sur {node}\u202f?",
  },
});
