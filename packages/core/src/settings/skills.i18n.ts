import { messages } from "../i18n/messages";

export const skillsCoreText = messages({
  en: {
    count: "{n:# skill|# skills}",
    turnedOff: "Turned off {what}. Sessions started from now on do without {n:it|them}.",
    turnedOn: "Turned on {what}. Sessions started from now on load {n:it|them}.",
  },
  fr: {
    count: "{n:# compétence|# compétences}",
    turnedOff:
      "Désactivé\u00a0: {what}. Les sessions démarrées à partir de maintenant fonctionnent sans {n:elle|elles}.",
    turnedOn:
      "Activé\u00a0: {what}. Les sessions démarrées à partir de maintenant {n:le chargent|les chargent}.",
  },
});
