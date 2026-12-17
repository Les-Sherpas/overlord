import { messages } from "@overlord/core/i18n/messages";

export const glanceText = messages({
  en: {
    asking: "asking you",
    failed: "failed",
    label: "Messages at a glance",
    needs: "{needs} <noun>{todo} </noun>{needs:needs|need} you",
    none: "No {todos} need you",
  },
  fr: {
    asking: "vous sollicitent",
    failed: "en échec",
    label: "Messages en un coup d'œil",
    needs: "{needs} <noun>{todo} </noun>{needs:vous attend|vous attendent}",
    none: "Rien ne vous attend parmi les {todos}",
  },
});
