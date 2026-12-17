import { messages } from "@overlord/core/i18n/messages";

export const installAppText = messages({
  en: {
    declined: "Not installed. Your browser's menu can still install it.",
    install: "Install Overlord",
    installed:
      "Installed, Overlord opens in its own window and loads even when your Mac can't be reached. {how}",
    ios: "In Safari, tap Share, then Add to Home Screen.",
    menu: "Use your browser's install action: its menu, the install icon in the address bar, or File > Add to Dock in Safari on a Mac.",
    offered: "Your browser can install it now.",
    standalone: "Overlord is running as an installed app on this device.",
  },
  fr: {
    declined: "Non installé. Le menu de votre navigateur permet encore de l'installer.",
    install: "Installer Overlord",
    installed:
      "Une fois installé, Overlord s'ouvre dans sa propre fenêtre et se charge même lorsque votre Mac est injoignable. {how}",
    ios: "Dans Safari, touchez Partager, puis Sur l'écran d'accueil.",
    menu: "Utilisez l'action d'installation de votre navigateur\u202f: son menu, l'icône d'installation dans la barre d'adresse, ou Fichier > Ajouter au Dock dans Safari sur un Mac.",
    offered: "Votre navigateur peut l'installer dès maintenant.",
    standalone: "Overlord fonctionne comme une app installée sur cet appareil.",
  },
});
