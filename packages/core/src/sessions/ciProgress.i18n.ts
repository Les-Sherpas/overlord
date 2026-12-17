import { messages } from "../i18n/messages";

export const ciProgressText = messages({
  en: {
    done: "CI {count} done",
    failed: "failed",
    left: "~{span} left",
    passed: "passed",
    pastUsual: "past its usual {span}",
    pastUsualTime: "past usual time",
    queued: "queued",
    running: "running",
    runningFor: "running {span}",
    tally: "{n} {state}",
    usually: "usually {span}",
  },
  fr: {
    done: "CI {count} terminés",
    failed: "en échec",
    left: "~{span} restant",
    passed: "réussi",
    pastUsual: "au-delà de sa durée habituelle de {span}",
    pastUsualTime: "au-delà de la durée habituelle",
    queued: "en attente",
    running: "en cours",
    runningFor: "en cours depuis {span}",
    tally: "{n} {state}",
    usually: "habituellement {span}",
  },
});
