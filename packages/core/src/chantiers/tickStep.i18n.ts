import { messages } from "../i18n/messages";

export const tickStepText = messages({
  en: {
    added: "Added to {chantier}: {text}",
    adding: "Adding the step…",
    addFailed: "add “{text}”",
    back: "Back: {text}",
    backFailed: "bring “{text}” back",
    bringingBack: "Bringing it back…",
    done: "Done: {text}",
    moving: "Moving it to the done file…",
    tickFailed: "tick “{text}”",
  },
  fr: {
    added: "Ajouté à {chantier}\u00a0: {text}",
    adding: "Ajout de l'étape…",
    addFailed: "ajouter «\u202f{text}\u202f»",
    back: "Rétabli\u00a0: {text}",
    backFailed: "rétablir «\u202f{text}\u202f»",
    bringingBack: "Rétablissement…",
    done: "Fait\u00a0: {text}",
    moving: "Déplacement vers le fichier des étapes faites…",
    tickFailed: "cocher «\u202f{text}\u202f»",
  },
});
