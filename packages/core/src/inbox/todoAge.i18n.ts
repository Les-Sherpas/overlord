import { messages } from "../i18n/messages";

export const todoAgeText = messages({
  en: {
    added: "Added {at}",
    asked: "asked",
    askedOn: "{verb} {at} on {channel}",
    commitAsked: "You accepted what the sender asked you to take on",
    commitMade: "You said you would do this",
    dueIn: "due in {n}d",
    dueToday: "due today",
    dueTomorrow: "due tomorrow",
    lastAsked: "{asked}, last asked {at}",
    overdue: "overdue",
    overdueDays: "overdue {n}d",
    youSaid: "you said",
  },
  fr: {
    added: "Ajoutée le {at}",
    asked: "demandé",
    askedOn: "{verb} le {at} sur {channel}",
    commitAsked: "Vous avez accepté ce que l'expéditeur vous a demandé de prendre en charge",
    commitMade: "Vous avez dit que vous le feriez",
    dueIn: "échéance dans {n}\u00a0j",
    dueToday: "échéance aujourd'hui",
    dueTomorrow: "échéance demain",
    lastAsked: "{asked}, dernière relance le {at}",
    overdue: "en retard",
    overdueDays: "en retard de {n}\u00a0j",
    youSaid: "dit",
  },
});
