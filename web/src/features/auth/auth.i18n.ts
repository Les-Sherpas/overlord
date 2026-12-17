import { messages } from "@overlord/core/i18n/messages";

export const authText = messages({
  en: {
    alreadySignedIn: "This browser already has a session.",
    checking: "Checking whether this browser is signed in…",
    continue: "Continue",
    details: "Details",
    finishSigningIn: "Finish signing in",
    freshNeeded:
      "This step needs a sign-in from the last five minutes. Sign in with your Google account.",
    noClient:
      "Google sign-in is off: this {workspace} has no Google OAuth client of its own yet. Everything else keeps running.",
    noClientFix:
      "Create an OAuth client of type <strong>Desktop app</strong> in Google Cloud Console, add its id and secret to <code>overlordd.json</code> as <id/> and <secret/>, then sign in again. Settings → Security can then seal the secret as <sealed/>.",
    noClientTitle: "Google sign-in is off",
    noOneAllowed:
      "This {workspace} lets no Google account in yet: the list of who may sign in is empty.",
    noOneAllowedFix:
      "Add your Google address to <allow/> in <code>overlordd.json</code> (several are separated by commas), then sign in again.",
    noOneAllowedTitle: "No one can sign in yet",
    openApp: "Open the app",
    pasteHint:
      "After Google, this browser opens a <code>127.0.0.1</code> page that can't load here. Copy its address from the address bar and paste it below.",
    pasteLabel: "Address of the page that didn't load",
    phone: "Signing in from a phone or another computer?",
    signIn: "Sign in",
    signInAgain: "Sign in again",
    signInHint: "Sign in with the Google account this Overlord lets in.",
    signInWithGoogle: "Sign in with Google",
    signedIn: "You're signed in",
    signingIn: "Signing in…",
    signingInStatus: "Signing in.",
  },
  fr: {
    alreadySignedIn: "Ce navigateur a déjà une session.",
    checking: "Vérification de la connexion de ce navigateur…",
    continue: "Continuer",
    details: "Détails",
    finishSigningIn: "Terminer la connexion",
    freshNeeded:
      "Cette étape demande une connexion datant de moins de cinq minutes. Connectez-vous avec votre compte Google.",
    noClient:
      "La connexion Google est désactivée\u00a0: cet {workspace} n'a pas encore de client OAuth Google à lui. Tout le reste continue de fonctionner.",
    noClientFix:
      "Créez un client OAuth de type <strong>Desktop app</strong> dans Google Cloud Console, ajoutez son identifiant et son secret à <code>overlordd.json</code> sous <id/> et <secret/>, puis reconnectez-vous. Réglages → Sécurité peut ensuite sceller le secret sous <sealed/>.",
    noClientTitle: "La connexion Google est désactivée",
    noOneAllowed:
      "Cet {workspace} n'accepte encore aucun compte Google\u00a0: la liste des personnes autorisées à se connecter est vide.",
    noOneAllowedFix:
      "Ajoutez votre adresse Google à <allow/> dans <code>overlordd.json</code> (séparez-en plusieurs par des virgules), puis reconnectez-vous.",
    noOneAllowedTitle: "Personne ne peut encore se connecter",
    openApp: "Ouvrir l'application",
    pasteHint:
      "Après Google, ce navigateur ouvre une page <code>127.0.0.1</code> qui ne peut pas se charger ici. Copiez son adresse depuis la barre d'adresse et collez-la ci-dessous.",
    pasteLabel: "Adresse de la page qui ne s'est pas chargée",
    phone: "Vous vous connectez depuis un téléphone ou un autre ordinateur\u202f?",
    signIn: "Se connecter",
    signInAgain: "Se reconnecter",
    signInHint: "Connectez-vous avec le compte Google que cet Overlord accepte.",
    signInWithGoogle: "Se connecter avec Google",
    signedIn: "Vous êtes connecté",
    signingIn: "Connexion…",
    signingInStatus: "Connexion en cours.",
  },
});
