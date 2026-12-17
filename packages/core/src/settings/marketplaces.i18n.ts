import { messages } from "../i18n/messages";

export const marketplacesCoreText = messages({
  en: {
    fromCount: "From {n:# marketplace|# marketplaces}",
    fromNone: "From no marketplace",
    mcpServers: "{n:# MCP server|# MCP servers}{state} ({names})",
    mcpServersOff: " off",
    noPlugin: "No plugin",
    pluginsInstalled: "{n:# plugin|# plugins}, {installed:# installed|# installed}",
    pluginsNoneInstalled: "{n:# plugin|# plugins}, none installed",
    skills: "{n:# skill|# skills}",
  },
  fr: {
    fromCount: "Depuis {n:# marketplace|# marketplaces}",
    fromNone: "Depuis aucune marketplace",
    mcpServers: "{n:# serveur MCP|# serveurs MCP}{state} ({names})",
    mcpServersOff: " désactivé",
    noPlugin: "Aucun plugin",
    pluginsInstalled: "{n:# plugin|# plugins}, {installed:# installé|# installés}",
    pluginsNoneInstalled: "{n:# plugin|# plugins}, aucun installé",
    skills: "{n:# compétence|# compétences}",
  },
});
