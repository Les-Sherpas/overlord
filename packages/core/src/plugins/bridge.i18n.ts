import { messages } from "../i18n/messages";

export const bridgeText = messages({
  en: {
    malformed: "The screen sent a message that is not part of contract 1: {problem}.",
    mint: "The host could not open the screen: {message}",
    notReady:
      "The screen's page loaded but did not say it was ready within 8 seconds: it is missing, or its script did not run.",
  },
  fr: {
    malformed: "L'écran a envoyé un message qui ne fait pas partie du contrat 1\u00a0: {problem}.",
    mint: "L'hôte n'a pas pu ouvrir l'écran\u00a0: {message}",
    notReady:
      "La page de l'écran s'est chargée mais n'a pas signalé être prête dans les 8 secondes\u00a0: elle est absente, ou son script ne s'est pas exécuté.",
  },
});
