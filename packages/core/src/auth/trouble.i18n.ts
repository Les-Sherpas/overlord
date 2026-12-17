import { messages } from "../i18n/messages";

export const troubleText = messages({
  en: {
    badPaste:
      "That isn't the address Google left you on. Copy the whole address of the page that didn't load, then paste it again.",
    disabled:
      'No Google account is allowed to sign in to this {workspace} yet. Add yours to the allowlist ("OVERLORD_AUTH_ALLOW") in overlordd.json, then sign in.',
    exchange:
      "Google didn't confirm the sign-in. Try again; if it repeats, check that this Mac can reach Google.",
    expired: "That sign-in took too long or was already used. Sign in with Google again.",
    failed: "Something went wrong. Try again.",
    incomplete: "The sign-in didn't complete. Sign in with Google again.",
    notAllowed:
      'That Google account isn\'t allowed to sign in to this {workspace}. Sign in with an allowed account, or add this one to the allowlist ("OVERLORD_AUTH_ALLOW") in overlordd.json.',
    notAnswering:
      "The {workspace} isn't answering. Check that it is running on your Mac, then try again.",
    origin:
      "This address isn't one the {workspace} accepts. Open the app from the Mac app instead.",
    refused: "The sign-in wasn't accepted. Sign in with Google again.",
    serverError:
      "The {workspace} hit an error. Try again; if it repeats, restart it from the Mac app.",
    tooMany: "Too many attempts. Wait a minute, then try again.",
    unconfigured:
      'Google sign-in is off: this {workspace} has no Google OAuth client of its own yet. Add a Google "Desktop app" OAuth client\'s id and secret to overlordd.json ("OVERLORD_GOOGLE_CLIENT_ID", "OVERLORD_GOOGLE_CLIENT_SECRET"), then sign in.',
  },
  fr: {
    badPaste:
      "Ce n'est pas l'adresse sur laquelle Google vous a laissé. Copiez l'adresse complète de la page qui ne s'est pas chargée, puis collez-la à nouveau.",
    disabled:
      "Aucun compte Google n'est encore autorisé à se connecter à cet {workspace}. Ajoutez le vôtre à la liste d'autorisation («\u202fOVERLORD_AUTH_ALLOW\u202f») dans overlordd.json, puis connectez-vous.",
    exchange:
      "Google n'a pas confirmé la connexion. Réessayez\u202f; si cela se reproduit, vérifiez que ce Mac peut joindre Google.",
    expired:
      "Cette connexion a pris trop de temps ou a déjà été utilisée. Connectez-vous à nouveau avec Google.",
    failed: "Une erreur s'est produite. Réessayez.",
    incomplete: "La connexion n'a pas abouti. Connectez-vous à nouveau avec Google.",
    notAllowed:
      "Ce compte Google n'est pas autorisé à se connecter à cet {workspace}. Connectez-vous avec un compte autorisé, ou ajoutez celui-ci à la liste d'autorisation («\u202fOVERLORD_AUTH_ALLOW\u202f») dans overlordd.json.",
    notAnswering:
      "L'{workspace} ne répond pas. Vérifiez qu'il tourne sur votre Mac, puis réessayez.",
    origin:
      "Cette adresse n'est pas acceptée par l'{workspace}. Ouvrez plutôt l'application depuis l'app Mac.",
    refused: "La connexion n'a pas été acceptée. Connectez-vous à nouveau avec Google.",
    serverError:
      "L'{workspace} a rencontré une erreur. Réessayez\u202f; si cela se reproduit, redémarrez-le depuis l'app Mac.",
    tooMany: "Trop de tentatives. Patientez une minute, puis réessayez.",
    unconfigured:
      "La connexion Google est désactivée\u00a0: cet {workspace} n'a pas encore de client OAuth Google à lui. Ajoutez l'identifiant et le secret d'un client OAuth Google de type «\u202fDesktop app\u202f» à overlordd.json («\u202fOVERLORD_GOOGLE_CLIENT_ID\u202f», «\u202fOVERLORD_GOOGLE_CLIENT_SECRET\u202f»), puis connectez-vous.",
  },
});
