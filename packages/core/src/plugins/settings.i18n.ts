import { messages } from "../i18n/messages";

export const pluginSettingsText = messages({
  en: {
    atMost: "At most {n:# character|# characters}.",
    mustMatch: "Must match {pattern}.",
    notTyped: "Not a typed setting.",
    range: "A number from {min} to {max}.",
    steps: "In steps of {step} from {min}.",
  },
  fr: {
    atMost: "{n:# caractère|# caractères} au maximum.",
    mustMatch: "Doit correspondre à {pattern}.",
    notTyped: "Ce réglage n'est pas typé.",
    range: "Un nombre de {min} à {max}.",
    steps: "Par pas de {step} à partir de {min}.",
  },
});
