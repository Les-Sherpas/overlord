import { messages } from "../i18n/messages";

export const mimicText = messages({
  en: {
    accountPoolLocked: "Account pool locked",
    checked: "Checked {when}",
    justNow: "just now",
    noAccountBadge: "No Claude account",
    noAccountFix: "Connect a Claude account below.",
    noAccountSays:
      "Mimic answers with its key, but has no Claude account connected: no model call can be made until one is.",
    noFallbackReady: "No fallback account ready",
    notAnsweringBadge: "Not answering",
    notAnsweringFix:
      "Start Mimic, or fix its address or key above; sessions go on by themselves once it answers.",
    notAnsweringSays:
      "Mimic does not answer at its address, or refuses its key: sessions' turns and overlord's own model calls fail until it does.",
    notConfiguredBadge: "Not set up",
    notConfiguredFix: "Set Mimic's address and key above.",
    notConfiguredSays: "No model call can be made until overlord knows where Mimic is.",
    readFailed: "Mimic's state could not be read: {error}",
    restoring: "Restoring its accounts",
    runningBadge: "Running",
    runningSays:
      "Mimic answers with its key. Every model call of overlord and of its sessions goes through it.",
  },
  fr: {
    accountPoolLocked: "Pool de comptes verrouillé",
    checked: "Vérifié {when}",
    justNow: "à l'instant",
    noAccountBadge: "Aucun compte Claude",
    noAccountFix: "Connectez un compte Claude ci-dessous.",
    noAccountSays:
      "Mimic répond avec sa clé, mais aucun compte Claude n'est connecté\u00a0: aucun appel de modèle n'est possible tant qu'il n'y en a pas.",
    noFallbackReady: "Aucun compte de secours prêt",
    notAnsweringBadge: "Ne répond pas",
    notAnsweringFix:
      "Démarrez Mimic, ou corrigez son adresse ou sa clé ci-dessus\u00a0; les sessions reprennent d'elles-mêmes dès qu'il répond.",
    notAnsweringSays:
      "Mimic ne répond pas à son adresse, ou refuse sa clé\u00a0: les tours des sessions et les appels de modèle d'overlord échouent tant qu'il ne répond pas.",
    notConfiguredBadge: "Non configuré",
    notConfiguredFix: "Renseignez l'adresse et la clé de Mimic ci-dessus.",
    notConfiguredSays:
      "Aucun appel de modèle n'est possible tant qu'overlord ne sait pas où se trouve Mimic.",
    readFailed: "Impossible de lire l'état de Mimic\u00a0: {error}",
    restoring: "Restauration de ses comptes",
    runningBadge: "En service",
    runningSays:
      "Mimic répond avec sa clé. Chaque appel de modèle d'overlord et de ses sessions passe par lui.",
  },
});
