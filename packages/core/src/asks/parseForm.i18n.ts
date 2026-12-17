import { messages } from "../i18n/messages";

export const parseFormText = messages({
  en: {
    atLeast: "At least {n:# characters|# characters}.",
    atMost: "At most {n:# characters|# characters}.",
    chooseOne: "Choose one.",
    chooseSome: "Choose at least one.",
    enterEmail: "Enter an email address, like name@example.com.",
    enterNumber: "Enter a number.",
    enterUrl: "Enter a full address, like https://example.com.",
    fromTo: "From {min} to {max}",
    noPattern: "Doesn't match the format the question asks for.",
    orLess: "{max} or less",
    orMore: "{min} or more",
    other: "Say what, or pick one of the options.",
    required: "Required.",
  },
  fr: {
    atLeast: "Au moins {n:# caractère|# caractères}.",
    atMost: "Au plus {n:# caractère|# caractères}.",
    chooseOne: "Choisir une option.",
    chooseSome: "Choisir au moins une option.",
    enterEmail: "Saisir une adresse e-mail, comme nom@exemple.com.",
    enterNumber: "Saisir un nombre.",
    enterUrl: "Saisir une adresse complète, comme https://example.com.",
    fromTo: "De {min} à {max}",
    noPattern: "Ne respecte pas le format demandé par la question.",
    orLess: "{max} ou moins",
    orMore: "{min} ou plus",
    other: "Préciser, ou choisir l'une des options.",
    required: "Obligatoire.",
  },
});
