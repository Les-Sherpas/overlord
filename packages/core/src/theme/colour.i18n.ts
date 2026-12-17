import { messages } from "../i18n/messages";

export const colourText = messages({
  en: {
    longerThan: "longer than {max} characters",
    notLiteral: "not a hex colour or an rgb(), hsl() or oklch() literal",
    takesNumbers: "{name}() takes 3 or 4 plain numbers",
  },
  fr: {
    longerThan: "plus long que {max} caractères",
    notLiteral: "ni une couleur hexadécimale, ni un littéral rgb(), hsl() ou oklch()",
    takesNumbers: "{name}() prend 3 ou 4 nombres simples",
  },
});
