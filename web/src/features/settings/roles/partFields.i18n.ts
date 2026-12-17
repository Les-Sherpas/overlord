import { messages } from "@overlord/core/i18n/messages";

export const partFieldsText = messages({
  en: {
    changedSince: "Changed since you opened it",
    changeOnlyFor: "Change it only for {role} instead?",
    drop: "Drop my edit",
    empty: "(empty)",
    forkFor: "Fork for {role}",
    movedBody:
      "This text was saved elsewhere (another tab, or someone else) since you started editing it, and saving yours would replace it. It reads now:",
    notSaved: "Not saved",
    reapply: "Reapply my edit",
    shared: "This part is shared",
    sharedBody:
      "This part is shared: saving changes it for {n:# role|# roles} ({names}) and their {sessions}. You confirm who it reaches before it is saved.",
  },
  fr: {
    changedSince: "Modifié depuis votre ouverture",
    changeOnlyFor: "Ne le modifier que pour {role}\u202f?",
    drop: "Abandonner ma modification",
    empty: "(vide)",
    forkFor: "Dupliquer pour {role}",
    movedBody:
      "Ce texte a été enregistré ailleurs (un autre onglet, ou quelqu'un d'autre) depuis que vous avez commencé à le modifier, et enregistrer le vôtre le remplacerait. Il se lit maintenant\u00a0:",
    notSaved: "Non enregistré",
    reapply: "Réappliquer ma modification",
    shared: "Cette partie est partagée",
    sharedBody:
      "Cette partie est partagée\u00a0: l'enregistrer la modifie pour {n:# rôle|# rôles} ({names}) et leurs {sessions}. Vous confirmez qui elle touche avant l'enregistrement.",
  },
});
