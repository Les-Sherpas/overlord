import { messages } from "../i18n/messages";

export const themeExportText = messages({
  en: {
    groupAccents:
      "Accents: the one cursor colour, its quiet fill, focus rings, selection and chat links",
    groupBorders: "Borders: three weights of rule, a field's edge and the rail's rule",
    groupStatus:
      "Status tones: each a soft fill, a border, a text colour and (not purple) a swatch",
    groupSurfaces: "Surfaces: the canvas, the working cards, the chrome and the chat's paper",
    groupText: "Text: body, secondary and faint ink",
    header1:
      "An Overlord colour theme. Edit the colours, then import this file in Settings > Appearance.",
    header2:
      "- name: shown in the theme select. A built-in's name is taken: change it, or the import is refused.",
    header3: "- base: the built-in theme ({ids}) a token left out is taken from.",
    header4: "  Delete the tokens you do not change and keep only the ones you do.",
    header5:
      "- Colours are hex (#rgb, #rgba, #rrggbb, #rrggbbaa) or rgb(), hsl() or oklch() literals, in quotes:",
    header6:
      "  an unquoted # starts a YAML comment. Nothing else (var(), url(), calc()) is accepted.",
    header7: "- light and dark are the two schemes; both are drawn from the same token names.",
  },
  fr: {
    groupAccents:
      "Accents\u00a0: l'unique couleur de curseur, son remplissage discret, les anneaux de focus, la sélection et les liens du chat",
    groupBorders:
      "Bordures\u00a0: trois épaisseurs de filet, le bord d'un champ et le filet du rail",
    groupStatus:
      "Tons d'état\u00a0: chacun un remplissage doux, une bordure, une couleur de texte et (sauf purple) une pastille",
    groupSurfaces: "Surfaces\u00a0: le fond, les cartes de travail, le cadre et le papier du chat",
    groupText: "Texte\u00a0: encre du corps, secondaire et pâle",
    header1:
      "Un thème de couleurs Overlord. Modifiez les couleurs, puis importez ce fichier dans Réglages > Apparence.",
    header2:
      "- name\u00a0: affiché dans la liste des thèmes. Le nom d'un thème intégré est déjà pris\u00a0: changez-le, sinon l'import est refusé.",
    header3: "- base\u00a0: le thème intégré ({ids}) d'où vient un jeton omis.",
    header4:
      "  Supprimez les jetons que vous ne changez pas et gardez seulement ceux que vous changez.",
    header5:
      "- Les couleurs sont des littéraux hexadécimaux (#rgb, #rgba, #rrggbb, #rrggbbaa) ou rgb(), hsl() ou oklch(), entre guillemets\u00a0:",
    header6:
      "  un # sans guillemets commence un commentaire YAML. Rien d'autre (var(), url(), calc()) n'est accepté.",
    header7:
      "- light et dark sont les deux schémas\u202f; tous deux reprennent les mêmes noms de jetons.",
  },
});
