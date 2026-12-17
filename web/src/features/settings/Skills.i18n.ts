import { messages } from "@overlord/core/i18n/messages";

export const skillsText = messages({
  en: {
    allOff: "All off",
    allOn: "All on",
    allSources: "All sources",
    builtIn: "Built in",
    dismissDropped: "Dismiss the dropped skill entries",
    dropped: "Role skill entries dropped",
    droppedEntry: "{entry} in {setting} of {where}",
    droppedList: "Dropped skill entries",
    droppedText:
      "Skill sources no longer exist, and these role entries named one omp does not know, so they were removed and the role no longer follows them. List skill names in Roles, under the role's Access, instead.",
    empty:
      "No skill yet: add one with <code>npx skills add</code> or <code>omp skill install</code>.",
    filter: "Filter skills",
    filterPlaceholder: "Filter by name or description",
    intro:
      "Skills come from omp: its marketplaces, the cross-agent folder <code>~/.agents/skills</code>, and its built-in skills. Turn off a skill you do not want; a change reaches the {sessions} started from now on. Add a skill with <code>npx skills add</code> (into <code>~/.agents/skills</code>), a marketplace or <code>omp skill install</code>; it appears here after the next read. Keep a skill a role needs in Roles, under the role's Access.",
    list: "Skills",
    noMatch: "No skill matches the filter.",
    notDone: "Not done",
    notRead: "Skills not read",
    on: "{name} on",
    reading: "Reading the skills…",
    source: "Source",
    turnOff: "Turn off the {n:# shown skills|# shown skills} that are on",
    turnOn: "Turn on the {n:# shown skills|# shown skills} that are off",
  },
  fr: {
    allOff: "Tout désactiver",
    allOn: "Tout activer",
    allSources: "Toutes les sources",
    builtIn: "Intégrée",
    dismissDropped: "Fermer les entrées de compétences retirées",
    dropped: "Entrées de compétences des rôles retirées",
    droppedEntry: "{entry} dans {setting} de {where}",
    droppedList: "Entrées de compétences retirées",
    droppedText:
      "Les sources de compétences n'existent plus, et ces entrées de rôle en nommaient une qu'omp ne connaît pas\u202f: elles ont donc été retirées et le rôle ne les suit plus. Listez plutôt les noms des compétences dans Rôles, sous l'Accès du rôle.",
    empty:
      "Aucune compétence pour l'instant\u202f: ajoutez-en une avec <code>npx skills add</code> ou <code>omp skill install</code>.",
    filter: "Filtrer les compétences",
    filterPlaceholder: "Filtrer par nom ou description",
    intro:
      "Les compétences viennent d'omp\u00a0: ses marketplaces, le dossier partagé entre agents <code>~/.agents/skills</code> et ses compétences intégrées. Désactivez une compétence dont vous ne voulez pas\u202f; une modification s'applique aux {sessions} démarrées à partir de maintenant. Ajoutez une compétence avec <code>npx skills add</code> (dans <code>~/.agents/skills</code>), une marketplace ou <code>omp skill install</code>\u202f; elle apparaît ici après la lecture suivante. Gardez une compétence dont un rôle a besoin dans Rôles, sous l'Accès du rôle.",
    list: "Compétences",
    noMatch: "Aucune compétence ne correspond au filtre.",
    notDone: "Échec",
    notRead: "Compétences non lues",
    on: "{name} activée",
    reading: "Lecture des compétences…",
    source: "Source",
    turnOff:
      "Désactiver {n:la compétence affichée qui est activée|les # compétences affichées qui sont activées}",
    turnOn:
      "Activer {n:la compétence affichée qui est désactivée|les # compétences affichées qui sont désactivées}",
  },
});
