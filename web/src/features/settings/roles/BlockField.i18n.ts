import { messages } from "@overlord/core/i18n/messages";

export const blockFieldText = messages({
  en: {
    cancel: "Cancel",
    edit: "Edit",
    editLabel: "Edit the {block} of {part}",
    edited: "edited",
    empty: "Empty",
    fieldLabel: "{part}: {block}",
    footer: "Footer",
    header: "Header",
    save: "Save",
    shippedChanged: "The shipped text changed",
    shippedChangedBody:
      "This {block} was edited here before the shipped text changed under it. Compare them, then save again or use the shipped text.",
    text: "Text",
    useShipped: "Use the shipped text",
  },
  fr: {
    cancel: "Annuler",
    edit: "Modifier",
    editLabel: "Modifier la partie «\u202f{block}\u202f» de {part}",
    edited: "modifié",
    empty: "Vide",
    fieldLabel: "{part}\u00a0: {block}",
    footer: "Pied",
    header: "En-tête",
    save: "Enregistrer",
    shippedChanged: "Le texte fourni a changé",
    shippedChangedBody:
      "Cette partie («\u202f{block}\u202f») a été modifiée ici avant que le texte fourni ne change en dessous. Comparez-les, puis enregistrez de nouveau ou utilisez le texte fourni.",
    text: "Texte",
    useShipped: "Utiliser le texte fourni",
  },
});
