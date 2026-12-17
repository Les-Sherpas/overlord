import { messages } from "@overlord/core/i18n/messages";

export const schedulesPageText = messages({
  en: {
    add: "Add schedule",
    addMenu: "Add schedule…",
    emptyDescription:
      "Nothing runs on a timer yet. Add a schedule to have a role start work at set times.",
    emptyTitle: "No schedules",
    example: 'every weekday at 9:00 · documentalist · "Summarise yesterday\'s merged PRs"',
    kind: "Kind",
    newSchedule: "New schedule",
    noneOfYours: "Nothing of yours runs on a timer yet.",
    noun: "{n:schedule|schedules}",
    readFailed: "Your schedules could not be read",
    retry: "Retry",
    search: "/ search schedules",
    showPanel: "Show its panel",
    title: "Schedules",
  },
  fr: {
    add: "Ajouter une planification",
    addMenu: "Ajouter une planification…",
    emptyDescription:
      "Rien ne s'exécute encore à heure fixe. Ajoutez une planification pour qu'un rôle se mette au travail à des heures définies.",
    emptyTitle: "Aucune planification",
    example:
      "chaque jour ouvré à 9h00 · documentalist · «\u202fRésumer les PR fusionnées hier\u202f»",
    kind: "Type",
    newSchedule: "Nouvelle planification",
    noneOfYours: "Rien de ce qui vous appartient ne s'exécute encore à heure fixe.",
    noun: "{n:planification|planifications}",
    readFailed: "Impossible de lire vos planifications",
    retry: "Réessayer",
    search: "/ rechercher des planifications",
    showPanel: "Afficher son panneau",
    title: "Planifications",
  },
});
