import { messages } from "../i18n/messages";

export const promptSaveText = messages({
  en: {
    partStale:
      "This part changed since it was read (revision {base}, now {now}). It is read again: save once more.",
    stackStale:
      "This role's stack changed since it was read (revision {revision}, now {now}). It is read again: make the change once more.",
  },
  fr: {
    partStale:
      "Cette partie a changé depuis sa lecture (révision {base}, désormais {now}). Elle est relue\u00a0: enregistrez à nouveau.",
    stackStale:
      "La pile de ce rôle a changé depuis sa lecture (révision {revision}, désormais {now}). Elle est relue\u00a0: refaites la modification.",
  },
});
