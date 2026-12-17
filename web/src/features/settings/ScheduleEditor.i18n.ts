import { messages } from "@overlord/core/i18n/messages";

export const scheduleEditorText = messages({
  en: {
    advanced: "Advanced",
    cancel: "Cancel",
    cronExpression: "Cron expression",
    description: "{description} Times are {zone}.",
    guided: "Guided",
    hint: "Five fields: minute hour day month weekday. Join several schedules with “;”.",
    meaning: "What it means",
    never: "Never: no date matches this schedule.",
    nextRuns: "Next runs",
    notSaved: "Not saved",
    save: "Save",
    saving: "Saving…",
    title: "Edit schedule <name/>",
  },
  fr: {
    advanced: "Avancé",
    cancel: "Annuler",
    cronExpression: "Expression cron",
    description: "{description} Les heures sont en {zone}.",
    guided: "Guidé",
    hint: "Cinq champs\u00a0: minute heure jour mois jour-de-semaine. Séparez plusieurs plannings par «\u202f;\u202f».",
    meaning: "Signification",
    never: "Jamais\u00a0: aucune date ne correspond à ce planning.",
    nextRuns: "Prochaines exécutions",
    notSaved: "Non enregistré",
    save: "Enregistrer",
    saving: "Enregistrement…",
    title: "Modifier le planning <name/>",
  },
});
