import { messages } from "../i18n/messages";

export const actionTipsText = messages({
  en: {
    cancelledTip: "Won't be done: called off on purpose. Closes {n:it|them}.",
    doneTip: "The work is finished. Closes {n:it|them}.",
    forWindow: "For {window}",
    forever: "Forever",
    handOff: "Hand off",
    handOffTip: "Send {these}, with source and context, to the {main}, who picks {n:it|them} up.",
    noiseTip:
      "The {scout} was wrong: never a real {todo}. Closes {n:it|them} and teaches the {scout}.",
    postpone: "Postpone",
    postponeTip: "Hide {these} for a while: back in the inbox when the time is up.",
    staleTip: "Was real but no longer matters: time overtook {n:it|them}. Closes {n:it|them}.",
    theseMany: "these {n} {todos}",
    theseOne: "this {todo}",
  },
  fr: {
    cancelledTip: "Ne se fera pas\u00a0: abandon volontaire. {n:La clôture|Les clôture}.",
    doneTip: "Le travail est terminé. {n:La clôture|Les clôture}.",
    forWindow: "Pendant {window}",
    forever: "Pour toujours",
    handOff: "Transmettre",
    handOffTip:
      "Envoyer {these}, avec source et contexte, à la {main}, qui {n:la|les} prend en charge.",
    noiseTip:
      "L'{scout} s'est trompé\u00a0: jamais une vraie {todo}. {n:La clôture|Les clôture} et instruit l'{scout}.",
    postpone: "Reporter",
    postponeTip:
      "Masquer {these} un moment\u00a0: retour dans la boîte de réception une fois le délai écoulé.",
    staleTip:
      "{n:Était réelle mais n'a plus d'importance|Étaient réelles mais n'ont plus d'importance}\u00a0: le temps {n:l'a dépassée|les a dépassées}. {n:La clôture|Les clôture}.",
    theseMany: "ces {n} {todos}",
    theseOne: "cette {todo}",
  },
});
