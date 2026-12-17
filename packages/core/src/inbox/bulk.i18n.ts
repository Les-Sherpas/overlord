import { messages } from "../i18n/messages";

export const bulkText = messages({
  en: {
    alreadySo: "; {n} already so",
    changeFailed: "change {n} {todos}",
    changed: "{n} {todos} {verb}",
    handOffVerb: "sent to the {main}",
    levelVerb: "set to priority {level}",
    partly: "{changed} of {total} {verb}; {refused} refused ({ids}): {reason}{left}",
    postponedFor: "postponed for {window}",
    postponedForever: "postponed forever",
    putBack: "put back",
    putBackDone: "{n} {todos} put back",
    undoFailed: "undo the change to {n} {todos}",
  },
  fr: {
    alreadySo: "\u202f; {n} déjà dans cet état",
    changeFailed: "modifier {n} {todos}",
    changed: "{n} {todos} {verb}",
    handOffVerb: "envoyées à la {main}",
    levelVerb: "passées en priorité {level}",
    partly:
      "{changed} sur {total} {verb}\u202f; refus pour {refused} ({ids})\u00a0: {reason}{left}",
    postponedFor: "reportées pour {window}",
    postponedForever: "reportées pour toujours",
    putBack: "remettre en place",
    putBackDone: "{n} {todos} remises en place",
    undoFailed: "annuler la modification de {n} {todos}",
  },
});
