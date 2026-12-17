import { messages } from "@overlord/core/i18n/messages";

export const terminalText = messages({
  en: {
    actionsArea: "Actions",
    connecting: "Connecting…",
    ended: "The shell ended. Close this tab, or open a new terminal.",
    lost: "The shell cannot be reached: it ended while this tab was away.",
    openFailed: "Couldn't open a terminal",
    retrying: "Reconnecting…",
    taken: "This terminal is open in another tab.",
    useHere: "Use it here",
  },
  fr: {
    actionsArea: "Actions",
    connecting: "Connexion…",
    ended: "Le shell s'est terminé. Fermez cet onglet, ou ouvrez un nouveau terminal.",
    lost: "Le shell est injoignable\u00a0: il s'est terminé pendant l'absence de cet onglet.",
    openFailed: "Impossible d'ouvrir un terminal",
    retrying: "Reconnexion…",
    taken: "Ce terminal est ouvert dans un autre onglet.",
    useHere: "L'utiliser ici",
  },
});
