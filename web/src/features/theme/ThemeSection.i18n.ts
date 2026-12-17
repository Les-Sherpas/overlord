import { messages } from "@overlord/core/i18n/messages";

export const themeSectionText = messages({
  en: {
    alreadyKept:
      "An imported theme with this name is already kept. To keep both, cancel and change the name in the file.",
    builtIn: "Built in",
    cancel: "Cancel",
    colourTheme: "Colour theme",
    dismissError: "Dismiss the import error",
    exportYaml: "Export YAML",
    fileTooBig: "The file is {size} bytes, over the limit.",
    full: "You can keep {max} custom themes: remove one, then import this again.",
    hint: "Five themes are built in. A theme is a YAML file: export one to see every colour, edit it in a text editor and import it back.",
    imported: "Imported",
    importedAndSwitched: "Imported {name} and switched to it.",
    importYaml: "Import YAML",
    notImported: "{file} was not imported",
    remove: "Remove",
    removed: "Removed {name}.",
    replace: "Replace",
    replaceTitle: "Replace {name}?",
    storeRefused: "This browser refused to store the theme (private mode or a full store).",
    themeFile: "Theme file",
  },
  fr: {
    alreadyKept:
      "Un thème importé portant ce nom est déjà conservé. Pour garder les deux, annulez et changez le nom dans le fichier.",
    builtIn: "Intégrés",
    cancel: "Annuler",
    colourTheme: "Thème de couleurs",
    dismissError: "Fermer l'erreur d'import",
    exportYaml: "Exporter en YAML",
    fileTooBig: "Le fichier fait {size} octets, au-delà de la limite.",
    full: "Vous pouvez conserver {max} thèmes personnalisés\u00a0: supprimez-en un, puis importez celui-ci à nouveau.",
    hint: "Cinq thèmes sont intégrés. Un thème est un fichier YAML\u00a0: exportez-en un pour voir toutes ses couleurs, modifiez-le dans un éditeur de texte et importez-le à nouveau.",
    imported: "Importés",
    importedAndSwitched: "{name} importé et appliqué.",
    importYaml: "Importer un YAML",
    notImported: "{file} n'a pas été importé",
    remove: "Supprimer",
    removed: "{name} supprimé.",
    replace: "Remplacer",
    replaceTitle: "Remplacer {name}\u202f?",
    storeRefused:
      "Ce navigateur a refusé d'enregistrer le thème (navigation privée ou stockage plein).",
    themeFile: "Fichier de thème",
  },
});
