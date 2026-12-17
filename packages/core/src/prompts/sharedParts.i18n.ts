import { messages } from "../i18n/messages";

export const sharedPartsText = messages({
  en: {
    changedSince: "{forked} · it changed since",
    facts: "{by} · revision {revision}",
    forkedFrom: "forked from {part} at revision {revision}",
    idMissing: "Give the part an id: lowercase words joined by dashes, like `review-basics`.",
    idTaken: "A part `{id}` exists already.",
    madeHere: "made here",
    shipped: "shipped",
    shippedEdited: "shipped, edited here",
  },
  fr: {
    changedSince: "{forked} · elle a changé depuis",
    facts: "{by} · révision {revision}",
    forkedFrom: "dupliquée depuis {part} à la révision {revision}",
    idMissing:
      "Donnez un identifiant à la partie\u00a0: des mots en minuscules reliés par des tirets, comme `review-basics`.",
    idTaken: "Une partie `{id}` existe déjà.",
    madeHere: "créée ici",
    shipped: "d'origine",
    shippedEdited: "d'origine, modifiée ici",
  },
});
