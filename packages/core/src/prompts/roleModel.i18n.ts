import { messages } from "../i18n/messages";

export const roleModelText = messages({
  en: {
    agentDefault: "the agent's default model",
    atEffort: "{model} at {effort} effort",
    notSet: "Not set",
    sameAs: "Same as the {main}",
    startsOn: "A new {role} starts on {on}; a live one keeps the model it runs.",
  },
  fr: {
    agentDefault: "le modèle par défaut de l'agent",
    atEffort: "{model} en effort {effort}",
    notSet: "Non défini",
    sameAs: "Comme pour {main}",
    startsOn:
      "Chaque {role} démarre désormais sur {on}\u202f; une instance déjà active garde le modèle qu'elle exécute.",
  },
});
