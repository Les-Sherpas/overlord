import { messages } from "../i18n/messages";

export const upgradeText = messages({
  en: {
    available: "Update available · {version}",
    checkedAt: "Releases checked at {time}.",
    checkedFailed: "Releases checked at {time}, which failed: {error}.",
    current: "Up to date",
    failed: "Upgrade failed",
    neverChecked: "GitHub has not been asked yet.",
    none: "none",
    now: "now",
    running: "Upgrading…",
    summaryAvailable: "Release {target} is out; {installed} is installed.",
    summaryFailed: "The upgrade to {target} failed ({outcome}). Upgrade now tries it again.",
    summaryLatest: "{installed} is the latest release.",
    summaryNoVersion: "This install names no release version.",
    summaryNoVersionWhy: "This install names no release version ({why}).",
    summaryPast: "{installed} is installed, past the newest release, {latest}.",
    summaryRunning: "Upgrading to {target} since {since}: the app restarts when it is done.",
    summaryUnchecked: "{installed} is installed; no release check has answered yet.",
    unknown: "Version unknown",
  },
  fr: {
    available: "Mise à jour disponible · {version}",
    checkedAt: "Versions vérifiées à {time}.",
    checkedFailed: "Versions vérifiées à {time}, sans succès\u00a0: {error}.",
    current: "À jour",
    failed: "Échec de la mise à jour",
    neverChecked: "GitHub n'a pas encore été interrogé.",
    none: "aucune",
    now: "maintenant",
    running: "Mise à jour…",
    summaryAvailable: "La version {target} est sortie\u202f; {installed} est installée.",
    summaryFailed:
      "La mise à jour vers {target} a échoué ({outcome}). «\u202fMettre à jour maintenant\u202f» la relance.",
    summaryLatest: "{installed} est la dernière version.",
    summaryNoVersion: "Cette installation n'indique aucune version.",
    summaryNoVersionWhy: "Cette installation n'indique aucune version ({why}).",
    summaryPast:
      "{installed} est installée, plus récente que la dernière version publiée, {latest}.",
    summaryRunning:
      "Mise à jour vers {target} depuis {since}\u00a0: l'application redémarre une fois terminé.",
    summaryUnchecked:
      "{installed} est installée\u202f; aucune vérification des versions n'a encore répondu.",
    unknown: "Version inconnue",
  },
});
