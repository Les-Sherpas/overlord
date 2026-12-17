import { messages } from "@overlord/core/i18n/messages";

export const browserText = messages({
  en: {
    browser: "Browser",
    browserOf: "Browser · {session}",
    connecting: "Connecting…",
    drivenBy: "Driven by {session}",
    handBack: "Hand back",
    heldByYou: "Held by you",
    noBrowser: "No server browser",
    noBrowserHint:
      "Agents have no browser of their own on this host. Set the host setting <code/> to the socket of a Chrome to turn it on.",
    noTabs: "No tabs open",
    noTabsFor: "No tabs for {session}",
    noTabsForHint: "This session has no page open in the server browser.",
    noTabsHint:
      "Pages sessions open through the server browser show here, with a way to take them over.",
    notAnswering: "The browser is not answering",
    notAnsweringHint:
      "The browser's host does not answer on its socket. Its tabs show here again once it does.",
    openedByYou: "Opened by you",
    page: "Browser page",
    pageHeld: "Browser page, held by you: keys and mouse go to the page",
    reconnect: "Reconnect",
    showEvery: "Show every tab",
    streamClosed: "The stream was closed.",
    tab: "Browser tab",
    tabGone: "This tab is gone: {reason}",
    takeOver: "Take over",
    untitled: "Untitled tab",
  },
  fr: {
    browser: "Navigateur",
    browserOf: "Navigateur · {session}",
    connecting: "Connexion…",
    drivenBy: "Piloté par {session}",
    handBack: "Rendre la main",
    heldByYou: "Entre vos mains",
    noBrowser: "Pas de navigateur serveur",
    noBrowserHint:
      "Les agents n'ont pas de navigateur à eux sur cet hôte. Réglez le paramètre d'hôte <code/> sur le socket d'un Chrome pour l'activer.",
    noTabs: "Aucun onglet ouvert",
    noTabsFor: "Aucun onglet pour {session}",
    noTabsForHint: "Cette session n'a aucune page ouverte dans le navigateur serveur.",
    noTabsHint:
      "Les pages que les sessions ouvrent dans le navigateur serveur s'affichent ici, avec un moyen d'en prendre le contrôle.",
    notAnswering: "Le navigateur ne répond pas",
    notAnsweringHint:
      "L'hôte du navigateur ne répond pas sur son socket. Ses onglets réapparaîtront ici dès qu'il répondra.",
    openedByYou: "Ouvert par vous",
    page: "Page du navigateur",
    pageHeld:
      "Page du navigateur, entre vos mains\u00a0: le clavier et la souris agissent sur la page",
    reconnect: "Se reconnecter",
    showEvery: "Afficher tous les onglets",
    streamClosed: "Le flux a été fermé.",
    tab: "Onglet du navigateur",
    tabGone: "Cet onglet n'existe plus\u00a0: {reason}",
    takeOver: "Prendre la main",
    untitled: "Onglet sans titre",
  },
});
