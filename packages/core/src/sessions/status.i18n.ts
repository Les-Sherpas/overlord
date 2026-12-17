import { messages } from "../i18n/messages";

export const statusText = messages({
  en: {
    ended: "{n:its session ended|their sessions ended}",
    notRunning: "{n:its session is not running|their sessions are not running}",
    stalled: "Stalled",
    stopped: "Stopped",
  },
  fr: {
    ended: "{n:sa session s'est terminée|leurs sessions se sont terminées}",
    notRunning: "{n:sa session ne tourne pas|leurs sessions ne tournent pas}",
    stalled: "Bloquée",
    stopped: "Arrêtée",
  },
});
