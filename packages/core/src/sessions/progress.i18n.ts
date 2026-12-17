import { messages } from "../i18n/messages";

export const progressWords = messages({
  en: {
    bar: "{percent}%, ±{margin} points, confidence {confidence}%",
    left: "about {n} min left",
    leftWith: "about {n} min left: {left}",
  },
  fr: {
    bar: "{percent}\u00a0%, ±{margin} points, confiance {confidence}\u00a0%",
    left: "environ {n} min restantes",
    leftWith: "environ {n} min restantes\u00a0: {left}",
  },
});
