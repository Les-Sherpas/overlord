import { messages } from "../i18n/messages";

export const consentText = messages({
  en: {
    act: "Act",
    anyTranscript: "Read what any session says and does, live",
    artifacts: "Read your artifacts in this {workspace}",
    asks: "Read the questions your sessions wait on in this {workspace}",
    cite: "Put citations in your message box",
    componentsNote:
      "These run in omp, unsandboxed: omp loads them into your sessions with its own trust model.",
    conversations: "Conversations",
    ecluse: "Read the merge queue écluse for this {workspace}'s repositories",
    files: "Read these files on this Mac: {paths}",
    githubAny: "Read anything every GitHub account Overlord has can read",
    githubOwner: "Read anything GitHub account {owner} can read",
    links: "Open pages on {origins}: data this plugin reads can be put in the address",
    mainTranscript: "Read what the {mainSession} says and does, live",
    mcpServer: "MCP server {name} ({transport}): {target}",
    network:
      "Send requests to and load content from {origins}: data this plugin reads can be sent there",
    outside: "Outside Overlord",
    pins: "Read your Brief in this {workspace}",
    pinsWrite: "Mark Brief items done",
    read: "{Workspace}, read",
    sessions: "Read your sessions in this {workspace}",
    skill: "Skill {name}",
    tickets: "Read your {tickets} in this {workspace}",
    todos: "Read your messages in this {workspace}",
  },
  fr: {
    act: "Agir",
    anyTranscript: "Lire ce que dit et fait n'importe quelle session, en direct",
    artifacts: "Lire vos artefacts dans cet {workspace}",
    asks: "Lire les questions auxquelles vos sessions attendent une réponse dans cet {workspace}",
    cite: "Placer des citations dans votre zone de message",
    componentsNote:
      "Ils s'exécutent dans omp, sans bac à sable\u00a0: omp les charge dans vos sessions selon son propre modèle de confiance.",
    conversations: "Conversations",
    ecluse: "Lire la file de fusion écluse des dépôts de cet {workspace}",
    files: "Lire ces fichiers sur ce Mac\u00a0: {paths}",
    githubAny: "Lire tout ce que peut lire n'importe quel compte GitHub d'Overlord",
    githubOwner: "Lire tout ce que peut lire le compte GitHub {owner}",
    links:
      "Ouvrir des pages sur {origins}\u00a0: les données que lit ce plugin peuvent être placées dans l'adresse",
    mainTranscript: "Lire ce que dit et fait la {mainSession}, en direct",
    mcpServer: "Serveur MCP {name} ({transport})\u00a0: {target}",
    network:
      "Envoyer des requêtes à {origins} et y charger du contenu\u00a0: les données que lit ce plugin peuvent y être envoyées",
    outside: "Hors d'Overlord",
    pins: "Lire votre Brief dans cet {workspace}",
    pinsWrite: "Marquer des éléments du Brief comme faits",
    read: "{Workspace}, lecture",
    sessions: "Lire vos sessions dans cet {workspace}",
    skill: "Skill {name}",
    tickets: "Lire vos {tickets} dans cet {workspace}",
    todos: "Lire vos messages dans cet {workspace}",
  },
});
