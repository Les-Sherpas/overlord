import { messages } from "@overlord/core/i18n/messages";

export const roleAccessText = messages({
  en: {
    allowed: "Allowed",
    allowedVerbs: "Allowed verbs",
    installedUnread: "The installed {many} could not be read.",
    intro:
      "What a {role}'s sessions start with, name by name. A change applies at a session's next start, a restart of Overlord included; a running session keeps what it started with until then.",
    none: "None",
    notAllowed: "Not allowed",
    notInstalled: "Not installed",
    notInstalledNote: "Named in the setting, matching nothing installed",
    offEverywhere: "Off for every role, under {link}",
    ompTools: "omp's own tools",
    ompToolsBody:
      "All of them: reading, editing and running files and commands. No setting filters them by role; Overlord's guard still checks each shell command a session runs.",
    readingThe: "Reading the {many}…",
    reading: "Reading…",
    readingVerbs: "Reading the verbs…",
    serverBrowser: "Server browser",
    serversSkillsUnread: "The installed servers and skills could not be read: {error}",
    showAll: "Show all {n}",
    showFewer: "Show fewer",
    stillOn:
      "Still on the access they started with: {names}. They get this one at their next start.",
    tryAgain: "Try again",
    turnedOff: "Turned off",
    verbs: "Overlord's verbs",
    verbsBody:
      "The tools of Overlord's own MCP server, which every session loads. The role sets them: no setting changes them.",
    verbsUnread: "The verbs could not be read.",
    verbsUnreadWhy: "The verbs could not be read: {error}",
  },
  fr: {
    allowed: "Autorisés",
    allowedVerbs: "Verbes autorisés",
    installedUnread: "Impossible de lire les {many} installés.",
    intro:
      "Ce avec quoi démarrent les sessions du rôle {role}, nom par nom. Une modification s'applique au prochain démarrage d'une session, redémarrage d'Overlord compris\u202f; une session en cours garde ce avec quoi elle a démarré jusque-là.",
    none: "Aucun",
    notAllowed: "Non autorisés",
    notInstalled: "Non installés",
    notInstalledNote: "Cités dans le réglage, ne correspondent à rien d'installé",
    offEverywhere: "Désactivés pour tous les rôles, sous {link}",
    ompTools: "Les outils propres à omp",
    ompToolsBody:
      "Tous\u00a0: lire, modifier et exécuter fichiers et commandes. Aucun réglage ne les filtre par rôle\u202f; la garde d'Overlord vérifie toujours chaque commande shell qu'une session exécute.",
    readingThe: "Lecture des {many}…",
    reading: "Lecture…",
    readingVerbs: "Lecture des verbes…",
    serverBrowser: "Navigateur du serveur",
    serversSkillsUnread: "Impossible de lire les serveurs et compétences installés\u00a0: {error}",
    showAll: "Tout afficher ({n})",
    showFewer: "Afficher moins",
    stillOn:
      "Encore sur l'accès avec lequel elles ont démarré\u00a0: {names}. Elles reçoivent celui-ci à leur prochain démarrage.",
    tryAgain: "Réessayer",
    turnedOff: "Désactivés",
    verbs: "Les verbes d'Overlord",
    verbsBody:
      "Les outils du serveur MCP propre à Overlord, que chaque session charge. Le rôle les fixe\u00a0: aucun réglage ne les change.",
    verbsUnread: "Impossible de lire les verbes.",
    verbsUnreadWhy: "Impossible de lire les verbes\u00a0: {error}",
  },
});
