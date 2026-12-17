import { messages } from "../i18n/messages";

export const sessionNodeText = messages({
  en: {
    asleep: "node asleep",
    lastLoad: "last load {ago}",
    load: "{lastLoad}, load {average}",
    noLoad: "no load yet",
    online: "online",
    parked: "{state}, parked {ago}",
    revoked: "node revoked",
    runsOn: "Runs on node {node} · {status} · {load}",
  },
  fr: {
    asleep: "nœud en veille",
    lastLoad: "dernière charge {ago}",
    load: "{lastLoad}, charge {average}",
    noLoad: "pas encore de charge",
    online: "en ligne",
    parked: "{state}, en pause {ago}",
    revoked: "nœud révoqué",
    runsOn: "S'exécute sur le nœud {node} · {status} · {load}",
  },
});
