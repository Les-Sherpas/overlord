import { messages } from "../i18n/messages";

export const cronText = messages({
  en: {
    and: "{items} and {last}",
    empty: "Enter a schedule: five fields, minute hour day month weekday.",
    everyDayAt: "Every day at {time}",
    everyDaysAt: "Every {days} at {time}",
    everyHour: "Every hour",
    everyHourAt: "Every hour at :{minute}",
    everyHours: "Every {n} hours",
    everyHoursAt: "Every {n} hours at :{minute}",
    everyMinute: "Every minute",
    everyMinutes: "Every {n} minutes",
    everyWeekdayAt: "Every weekday at {time}",
    fieldCount:
      "“{part}” has {n:# field|# fields}: a schedule has five (minute hour day month weekday).",
    monthlyAt: "On the {nth} of every month at {time}",
    runOn: "{weekday} {day} {month}, {time}",
    today: "today {time}",
    tomorrow: "tomorrow {time}",
  },
  fr: {
    and: "{items} et {last}",
    empty:
      "Saisissez une planification\u00a0: cinq champs, minute heure jour mois jour-de-la-semaine.",
    everyDayAt: "Tous les jours à {time}",
    everyDaysAt: "Chaque {days} à {time}",
    everyHour: "Toutes les heures",
    everyHourAt: "Toutes les heures, à la minute {minute}",
    everyHours: "Toutes les {n} heures",
    everyHoursAt: "Toutes les {n} heures, à la minute {minute}",
    everyMinute: "Toutes les minutes",
    everyMinutes: "Toutes les {n} minutes",
    everyWeekdayAt: "Du lundi au vendredi à {time}",
    fieldCount:
      "«\u202f{part}\u202f» a {n:# champ|# champs}\u00a0: une planification en a cinq (minute heure jour mois jour-de-la-semaine).",
    monthlyAt: "Le {nth} de chaque mois à {time}",
    runOn: "{weekday} {day} {month}, {time}",
    today: "aujourd'hui {time}",
    tomorrow: "demain {time}",
  },
});
