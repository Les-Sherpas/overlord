/** The French of every text `serverTexts.json` lists (`serverText`), keyed by its English. */
export const SERVER_TEXTS_FR: Readonly<Record<string, string>> = {
  "A CLI verb may run this long on overlordd (dispatch, wait-joined hold the request). 10 min default; a caller that really waits passes --timeout":
    "Durée maximale d'exécution d'un verbe CLI sur overlordd (dispatch, wait-joined retiennent la requête). 10 min par défaut\u202f; un appelant qui attend vraiment passe --timeout",
  "A Keep in mind note with no end condition lives this long.":
    "Une note Keep in mind sans condition de fin vit aussi longtemps.",
  "A `run_process` run that uses almost no CPU and prints nothing this long is reported to the main session once, with its last output. A compile or test that works never reads hung.":
    "Un run `run_process` qui n'utilise presque pas de CPU et n'affiche rien pendant ce délai est signalé une fois à la {t_main_session}, avec sa dernière sortie. Une compilation ou un test qui avance n'est jamais jugé figé.",
  "A callable merge slot's orchestrator idle this long is nudged. 10 min. The timeouts review recommends 5 min: 10 wastes half the slot's life":
    "L'{t_orchestrator} d'un slot de fusion appelable resté sans activité pendant ce délai est relancé. 10 min. La revue des délais recommande 5 min\u00a0: 10 gaspille la moitié de la vie du slot",
  "A change waiting for its merge with no progress this long is reported to the main session once, with what holds it.":
    "Un changement qui attend sa fusion sans progrès pendant ce délai est signalé une fois à la {t_main_session}, avec ce qui le retient.",
  "A declared wait (subject_wait) may stay open this long before the ticket reads stalled again. 2 h: a declared wait can honestly take hours":
    "Une attente déclarée (subject_wait) peut rester ouverte ce délai avant que la {t_ticket} ne soit de nouveau jugée à l'arrêt. 2 h\u00a0: une attente déclarée peut honnêtement durer des heures",
  "A document pin lives this long unless --expires says otherwise.":
    "Une {t_pin} de document vit ce délai, sauf si --expires dit autre chose.",
  "A documentalist has no pull request to merge, so overlord closes its task once its session was idle this long, unless it closed it first. The session is retired with it.":
    "Une {t_documentalist} n'a aucune pull request à fusionner\u00a0: overlord clôt donc sa {t_ticket} quand sa {t_session} est restée {t_idle} pendant ce délai, sauf si elle l'a clôturée avant. La {t_session} est retirée avec elle.",
  "A held ticket with no activity (session write, commit, working session) this long is a stall. 10 min: the shortest that does not fire on slow network reads":
    "Une {t_ticket} retenue sans aucune activité (écriture de {t_session}, commit, {t_session} au travail) pendant ce délai est à l'arrêt. 10 min\u00a0: le plus court qui ne se déclenche pas sur des lectures réseau lentes",
  "A lavish page capability link opens this long. 12 h. The timeouts review recommends 1 h: a capability link opens for an hour, not 12. Holds at once, for links already handed out too":
    "Un lien d'accès à une page lavish s'ouvre pendant ce délai. 12 h. La revue des délais recommande 1 h\u00a0: un lien d'accès s'ouvre une heure, pas 12. Vaut immédiatement, y compris pour les liens déjà distribués",
  "A markdown file of chantiers: a `## Title` per chantier, one `- [ ]` (to do), `- [~]` (doing, optionally ending ` · 40%`) or `- [x]` (done) line per step. A step carrying `[ticket:<slug>]` is ticked by overlordd once that ticket is closed. The dashboard's Chantiers card lists the steps not done, and shows only once this and the done file are both set. Absolute, or ~/… for your home directory.":
    "Un fichier markdown de chantiers\u00a0: un `## Titre` par chantier, une ligne par étape\u00a0: `- [ ]` (à faire), `- [~]` (en cours, pouvant se terminer par ` · 40%`) ou `- [x]` (fait). Une étape portant `[ticket:<slug>]` est cochée par overlordd dès que ce ticket est clôturé. La carte Chantiers du tableau de bord liste les étapes non terminées, et ne s'affiche que lorsque ce fichier et le fichier des faits sont tous deux définis. Chemin absolu, ou ~/… pour votre dossier personnel.",
  "A node keeps an unanswered approval request this long, then forgets it. 1 h: an approval is a security grant. Read when the node daemon starts: restart it to change this":
    "Un nœud garde une demande d'approbation sans réponse pendant ce délai, puis l'oublie. 1 h\u00a0: une approbation est une autorisation de sécurité. Lu au démarrage du démon du nœud\u00a0: redémarrez-le pour changer cette valeur",
  "A node with less free disk is passed over when work is placed, unless you name it.":
    "Un nœud qui a moins d'espace disque libre est écarté lors du placement du travail, sauf si vous le nommez.",
  "A note ending on a pull request lives this long unless --expires says otherwise.":
    "Une note qui se termine sur une pull request vit ce délai, sauf si --expires dit autre chose.",
  'A path a node\'s replica never copies: git ignores it and it matches one of these globs. A JSON list of {"glob", "kind"}, kind build_output, dependencies or cache; every other file travels, secrets included. Empty: every file travels.':
    'Un chemin que la réplique d\'un nœud ne copie jamais\u00a0: git l\'ignore et il correspond à l\'un de ces globs. Une liste JSON de {"glob", "kind"}, kind valant build_output, dependencies ou cache\u202f; tous les autres fichiers voyagent, secrets compris. Vide\u00a0: tous les fichiers voyagent.',
  "A provider error older than this no longer counts as live for its session.":
    "Une erreur de fournisseur plus ancienne que ce délai ne compte plus comme active pour sa {t_session}.",
  "A pull request outside the allowed paths is still low-risk when it changes at most this many lines and touches no protected path. 0 leaves only the allowed paths.":
    "Une pull request hors des chemins autorisés reste à faible risque quand elle modifie au plus ce nombre de lignes et ne touche aucun chemin protégé. 0 ne laisse que les chemins autorisés.",
  "A pull request whose checks failed this long, with its session idle or waiting and no check running, gets one nudge naming them; the same time later the main session is told once.":
    "Une pull request dont les checks échouent depuis ce délai, avec sa {t_session} {t_idle} ou en attente et aucun check en cours, reçoit une relance qui les nomme\u202f; au bout du même délai, la {t_main_session} en est informée une fois.",
  "A pushed main commit with no check after this long counts as having no pipeline. GitHub Actions lists a queued check within seconds of the push; the margin covers a slow runner queue":
    "Un commit poussé sur main sans aucun check après ce délai compte comme n'ayant pas de pipeline. GitHub Actions liste un check en file en quelques secondes après le push\u202f; la marge couvre une file de runners lente",
  "A rate limit on an account that had none for this long starts a new episode, which opens a debugger task (one at a time).":
    "Une limite de débit sur un compte qui n'en avait pas depuis ce délai ouvre un nouvel épisode, qui ouvre une {t_ticket} de débogage (une à la fois).",
  "A review waiting this long for a reviewer is reported to the main session once. A review pinned to a reviewer goes to that one and never waits for an idle one.":
    "Une relecture qui attend un {t_reviewer} pendant ce délai est signalée une fois à la {t_main_session}. Une relecture épinglée à un {t_reviewer} va à celui-ci et n'attend jamais qu'un {t_reviewer} se libère.",
  "A reviewer idle on a review with no verdict this long is told to record it. After the same time again, the review returns to the queue and the main session is told once.":
    "Un {t_reviewer} sans activité sur une relecture sans verdict pendant ce délai reçoit l'instruction de l'enregistrer. Au bout du même délai, la relecture retourne dans la file et la {t_main_session} en est informée une fois.",
  "A reviewer slot whose spawn failed waits this long before the next try. 10 min (keep)":
    "Un emplacement de {t_reviewer} dont le démarrage a échoué attend ce délai avant le prochain essai. 10 min (à conserver)",
  'A reviewer still on one review this long is told to record its verdict, and reported to the main session once, and again after the delay of "Stalled: minutes before the one reminder". After the same time again with still no verdict, the review returns to the queue and the main session is told once.':
    "Un {t_reviewer} toujours sur la même relecture pendant ce délai reçoit l'instruction d'enregistrer son verdict, la {t_main_session} en est informée une fois, et de nouveau après le délai de «\u202fÀ l'arrêt\u00a0: minutes avant l'unique rappel\u202f». Au bout du même délai encore sans verdict, la relecture retourne dans la file et la {t_main_session} en est informée une fois.",
  "A secret-change grant stays good this long if no change spends it.":
    "Une autorisation de changement de secret reste valable ce délai si aucun changement ne la consomme.",
  "A session idle this long is marked as one to retire; nothing is retired by itself.":
    "Une {t_session} {t_idle} pendant ce délai est marquée comme à retirer\u202f; rien n'est retiré automatiquement.",
  "A session idle this long on a held ticket is mailed its thread once, before any alert. 3 min (keep): the cheap first rung":
    "Une {t_session} {t_idle} pendant ce délai sur une {t_ticket} retenue reçoit une fois son fil par courrier, avant toute alerte. 3 min (à conserver)\u00a0: le premier échelon, peu coûteux",
  "A session whose file has not grown this long, no tool call in flight, pane working, reads hung. 10 min: covers a long thinking turn":
    "Une {t_session} dont le fichier n'a pas grossi pendant ce délai, sans appel d'outil en cours et avec un volet au travail, est jugée figée. 10 min\u00a0: couvre un long tour de réflexion",
  "A session working this long without a commit, a note, a worktree change or watcher progress is reported to the main session once.":
    "Une {t_session} au travail pendant ce délai sans commit, sans note, sans changement de worktree ni progrès du watcher est signalée une fois à la {t_main_session}.",
  "A stall still there this long after its notice is reported to the main session once more.":
    "Un arrêt toujours présent ce délai après son avis est signalé une fois de plus à la {t_main_session}.",
  "A summarizing (compaction) command may take this long. 10 min: already a slow model call. Read once by each daemon that runs sessions (overlordd and a node's), when it starts: restart it to change this":
    "Une commande de résumé (compactage) peut durer ce délai. 10 min\u00a0: déjà un appel de modèle lent. Lu une fois par chaque démon qui exécute des {t_session_many} (overlordd et celui d'un nœud), à son démarrage\u00a0: redémarrez-le pour changer cette valeur",
  "A task expected to take longer, or marked durable, runs on this server rather than on a node, unless you name the node.":
    "Une {t_ticket} qui devrait durer plus longtemps, ou marquée durable, s'exécute sur ce serveur plutôt que sur un nœud, sauf si vous nommez le nœud.",
  "A ticket opened this long with nothing from its session reads assigned-no-turn. 10 min. The timeouts review recommends 5 min: past any dispatch latency":
    "Une {t_ticket} ouverte depuis ce délai sans rien venant de sa {t_session} est lue assigned-no-turn. 10 min. La revue des délais recommande 5 min\u00a0: au-delà de toute latence de dispatch",
  "A ticket waiting on the main session's answer reminds the main session after this long, once per wait. 1 h: one reminder per wait; an hour of main being busy is worth a nudge":
    "Une {t_ticket} qui attend la réponse de la {t_main_session} la lui rappelle après ce délai, une fois par attente. 1 h\u00a0: un rappel par attente\u202f; une heure d'occupation de la {t_main_session} mérite une relance",
  "A yes covers its branch for the window below, then lapses; the user may revoke it sooner.":
    "Un oui couvre sa branche pendant la fenêtre ci-dessous, puis expire\u202f; l'utilisateur peut le révoquer plus tôt.",
  "A yes covers its branch until the user revokes it.":
    "Un oui couvre sa branche jusqu'à ce que l'utilisateur le révoque.",
  "A yes covers its repository for the window below, then lapses; the user may revoke it sooner.":
    "Un oui couvre son dépôt pendant la fenêtre ci-dessous, puis expire\u202f; l'utilisateur peut le révoquer plus tôt.",
  "A yes covers its repository until the user revokes it.":
    "Un oui couvre son dépôt jusqu'à ce que l'utilisateur le révoque.",
  API: "API",
  "API listen address": "Adresse d'écoute de l'API",
  Absolute: "Absolu",
  "Add a secret…": "Ajouter un secret…",
  "Admin contact": "Contact administrateur",
  "After an applied secret change, the next one is refused for this long.":
    "Après un changement de secret appliqué, le suivant est refusé pendant ce délai.",
  "An `ask until revoked` yes covers its repository this many minutes and then lapses, until the user revokes it sooner; `ask once` never lapses.":
    "Un oui `ask until revoked` couvre son dépôt pendant ce nombre de minutes, puis expire, sauf révocation plus tôt par l'utilisateur\u202f; `ask once` n'expire jamais.",
  "An `ask until revoked` yes to push covers its branch this many minutes and then lapses, unless the user revokes it sooner; `ask once` never lapses.":
    "Un oui `ask until revoked` pour pousser couvre sa branche pendant ce nombre de minutes, puis expire, sauf révocation plus tôt par l'utilisateur\u202f; `ask once` n'expire jamais.",
  "An approved command may run on a node this long. 1 h (keep): an approved command on a node. Read when the node daemon starts: restart it to change this":
    "Une commande approuvée peut s'exécuter sur un nœud pendant ce délai. 1 h (à conserver)\u00a0: une commande approuvée sur un nœud. Lu au démarrage du démon du nœud\u00a0: redémarrez-le pour changer cette valeur",
  "An idle session on an open ticket is nudged once its last turn or claim is this old. 10 min. The timeouts review recommends 5 min: worth one nudge; 10 wastes it on a lunch break":
    "Une {t_session} {t_idle} sur une {t_ticket} ouverte est relancée dès que son dernier tour ou sa dernière prise en charge a cet âge. 10 min. La revue des délais recommande 5 min\u00a0: vaut une relance\u202f; 10 la gaspille sur une pause déjeuner",
  "An upgrade handoff with no install and no result by then is reported failed. 1.5 h. The timeouts review recommends 30 min: past that the upgrade has failed":
    "Une passation de mise à niveau sans installation ni résultat à ce terme est signalée en échec. 1,5 h. La revue des délais recommande 30 min\u00a0: au-delà, la mise à niveau a échoué",
  "Anthropic rate limits: minutes between episodes per account":
    "Limites de débit Anthropic\u00a0: minutes entre deux épisodes par compte",
  "Any plain push to a protected branch goes through, as the user's would; each is recorded.":
    "Tout push simple vers une branche protégée passe, comme celui de l'utilisateur\u202f; chacun est enregistré.",
  "Approval request TTL: seconds a node keeps an unanswered request":
    "TTL des demandes d'approbation\u00a0: secondes pendant lesquelles un nœud garde une demande sans réponse",
  "Approval run: seconds an approved command may run on a node":
    "Exécution approuvée\u00a0: secondes pendant lesquelles une commande approuvée peut s'exécuter sur un nœud",
  "Artifact retention: seconds an ended artifact is kept":
    "Rétention des artefacts\u00a0: secondes de conservation d'un artefact terminé",
  Ask: "Demander",
  "Ask every time": "Demander à chaque fois",
  "Ask once": "Demander une fois",
  "Ask once until revoked": "Demander une fois, jusqu'à révocation",
  "Ask once until revoked: minutes a yes lasts":
    "Demander une fois, jusqu'à révocation\u00a0: minutes de validité d'un oui",
  "At most one idle nudge per session within this window, whatever the ticket. 10 min: at most one nudge per session per 10 min":
    "Au plus une relance d'inactivité par {t_session} dans cette fenêtre, quelle que soit la {t_ticket}. 10 min\u00a0: au plus une relance par {t_session} toutes les 10 min",
  "Authorization TTL: seconds a secret-change grant stays good":
    "TTL des autorisations\u00a0: secondes de validité d'une autorisation de changement de secret",
  "Auto-merge": "Fusion automatique",
  "Automation, upgrades, backup and telemetry":
    "Automatisation, mises à niveau, sauvegarde et télémétrie",
  "BGE small, in-process on the CPU": "BGE small, dans le processus, sur le CPU",
  "Background job workers": "Workers des travaux de fond",
  "Backup age identity file": "Fichier d'identité age de sauvegarde",
  "Backup age recipient": "Destinataire age de sauvegarde",
  "Backup retention: seconds of backups kept":
    "Rétention des sauvegardes\u00a0: secondes de sauvegardes conservées",
  "Backup target": "Cible de sauvegarde",
  "Backup workspace": "{T_workspace} de sauvegarde",
  "Backups kept: 48 hourly, 30 daily.":
    "Sauvegardes conservées\u00a0: 48 horaires, 30 quotidiennes.",
  "CLI verb timeout: seconds a verb may run on overlordd":
    "Délai des verbes CLI\u00a0: secondes qu'un verbe peut durer sur overlordd",
  "Callable nudge: seconds an uncalled slot waits before its orchestrator is nudged":
    "Relance d'appel\u00a0: secondes qu'un slot non appelé attend avant que son {t_orchestrator} soit relancé",
  "Callable pin: seconds before the main session gets a pin":
    "{T_pin} d'appel\u00a0: secondes avant que la {t_main_session} reçoive une {t_pin}",
  "Capability TTL: seconds a lavish capability link opens":
    "TTL des liens d'accès\u00a0: secondes d'ouverture d'un lien d'accès lavish",
  "Ceiling on either of the two above. 2 h (keep): the ceiling":
    "Plafond de chacun des deux réglages ci-dessus. 2 h (à conserver)\u00a0: le plafond",
  "Chantiers done file": "Fichier des chantiers faits",
  "Chantiers file": "Fichier des chantiers",
  "Chantiers weekly: week starts on": "Hebdo des chantiers\u00a0: la semaine commence le",
  "Chantiers: section for new steps": "Chantiers\u00a0: section des nouvelles étapes",
  "Chat navigator titles": "Titres du navigateur de chat",
  "Chat navigator: model": "Navigateur de chat\u00a0: modèle",
  "Chat navigator: model-written titles": "Navigateur de chat\u00a0: titres écrits par un modèle",
  "Check names that never keep a slot from being called or landed, comma separated, case-insensitive; `*` stays inside a `/` segment. Empty by default: every check gates.":
    "Noms de checks qui n'empêchent jamais d'appeler ou de faire atterrir un slot, séparés par des virgules, sans tenir compte de la casse\u202f; `*` reste dans un segment `/`. Vide par défaut\u00a0: tous les checks bloquent.",
  "Checks a call ignores": "Checks ignorés par un appel",
  "Chrome for plugin screenshots": "Chrome pour les captures d'écran des plugins",
  "Command footprint": "Empreinte des commandes",
  "Compaction timeout: seconds a summarizing command may take":
    "Délai de compactage\u00a0: secondes que peut durer une commande de résumé",
  "Conventional Commit owners": "Propriétaires Conventional Commit",
  "Default run time of a run_process command. 30 min (keep): exempt under the rule":
    "Durée d'exécution par défaut d'une commande run_process. 30 min (à conserver)\u00a0: exemptée par la règle",
  "Default wait of a run_process request for its admit. 15 min waiting for room":
    "Attente par défaut d'une requête run_process avant son admission. 15 min d'attente de place",
  Delta: "Delta",
  "Document pin lifetime: days a document pin lives":
    "Durée de vie d'une {t_pin} de document\u00a0: jours de vie d'une {t_pin} de document",
  "Empty: every skill, `research` and `cite-or-refuse` included (the documentalist's truth-first work runs on them). The other profiles deny those two by default.":
    "Vide\u00a0: toutes les skills, `research` et `cite-or-refuse` comprises (le travail de vérité d'abord des {t_documentalist_many} en dépend). Les autres profils refusent ces deux-là par défaut.",
  English: "English",
  "Estimates the CPU and memory of each repository's build and test commands, so the sessions' runs of them queue by that estimate.":
    "Estime le CPU et la mémoire des commandes de build et de test de chaque dépôt, pour que les exécutions des {t_session_many} se mettent en file selon cette estimation.",
  "Every secret stored and every backup taken from now on is sealed to this key: one the backup identity can't open leaves them unreadable.":
    "Chaque secret stocké et chaque sauvegarde faite à partir de maintenant est scellé avec cette clé\u00a0: une clé que l'identité de sauvegarde ne peut pas ouvrir les rend illisibles.",
  "Export log lines": "Exporter les lignes de journal",
  "Fallback model on a provider refusal": "Modèle de repli en cas de refus du fournisseur",
  "For every workspace on this Mac. On: sessions' builds, tests and linters wait for room in CPU and memory. Off: they run at once.":
    "Pour tous les {t_workspace_many} de ce Mac. Activé\u00a0: les builds, tests et linters des {t_session_many} attendent de la place en CPU et en mémoire. Désactivé\u00a0: ils s'exécutent immédiatement.",
  "For every workspace on this Mac. On: the Inbox, the todo tools and the Scouts settings appear (Panel → Show Todos must be on too). Off: they are hidden and sessions cannot use them; the todos stay in Vigie.":
    "Pour tous les {t_workspace_many} de ce Mac. Activé\u00a0: l'Inbox, les outils des {t_todo_many} et les réglages des {t_scout_many} apparaissent (Panel → Afficher {T_todo_many} doit aussi être activé). Désactivé\u00a0: ils sont masqués et les {t_session_many} ne peuvent pas les utiliser\u202f; les {t_todo_many} restent dans Vigie.",
  "For every workspace on this Mac. On: traces and metrics are sent to your OpenTelemetry collector. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Pour tous les {t_workspace_many} de ce Mac. Activé\u00a0: les traces et les métriques sont envoyées à votre collecteur OpenTelemetry. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "For every workspace on this Mac: a session's agent idle this long (no turn, no question, no tool or process running, nobody watching it) is stopped and its build output (CACHEDIR.TAG-signed directories such as target/) trimmed; its conversation is kept, and anything sent to it resumes it first. 0 never hibernates. The main session never hibernates. Read once by each daemon that runs sessions (overlordd and a node's), when it starts: restart it to change this":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: l'agent d'une {t_session} {t_idle} pendant ce délai (aucun tour, aucune question, aucun outil ni processus en cours, personne ne l'observe) est arrêté et sa sortie de build (dossiers signés CACHEDIR.TAG comme target/) allégée\u202f; sa conversation est conservée, et tout ce qui lui est envoyé la reprend d'abord. 0 ne met jamais en veille. La {t_main_session} n'est jamais mise en veille. Lu une fois par chaque démon qui exécute des {t_session_many} (overlordd et celui d'un nœud), à son démarrage\u00a0: redémarrez-le pour changer cette valeur",
  "For every workspace on this Mac: how many queued jobs (scans, backups, syncs) run at once. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: combien de travaux en file ({t_scan_many}, sauvegardes, synchronisations) s'exécutent à la fois. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "For every workspace on this Mac: plugin folders under development, comma separated, each an absolute path or one under ~/. Each shows its dock screens as `<name>@dev` without an install, reloads when a file under its web/ is saved, and loads its skills and MCP servers into the sessions started after the change. `overlord plugin check <folder>` says what is wrong with one.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: les dossiers de plugins en développement, séparés par des virgules, chacun un chemin absolu ou sous ~/. Chacun affiche ses écrans du dock en `<name>@dev` sans installation, se recharge quand un fichier sous son web/ est enregistré, et charge ses skills et serveurs MCP dans les {t_session_many} démarrées après le changement. `overlord plugin check <folder>` dit ce qui ne va pas dans l'un d'eux.",
  "For every workspace on this Mac: the Chrome or Chromium `overlord plugin screenshot` renders a plugin's screens with, an absolute path or a program on PATH. Empty: the Chrome omp downloaded (~/.omp/puppeteer), else google-chrome or chromium on PATH.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: le Chrome ou Chromium avec lequel `overlord plugin screenshot` rend les écrans d'un plugin, un chemin absolu ou un programme du PATH. Vide\u00a0: le Chrome téléchargé par omp (~/.omp/puppeteer), sinon google-chrome ou chromium du PATH.",
  "For every workspace on this Mac: the client id of this install's own Google OAuth client, which the web app's \"Sign in with Google\" uses. Create it in Google Cloud Console → APIs & Services → Clients, of type Desktop app (no redirect URI to register: Google accepts http://localhost and http://127.0.0.1 on any port for it), and set its client secret as the perso secret GOOGLE_CLIENT_SECRET. Unset: Google sign-in is off, and everything else works.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: l'identifiant du client Google OAuth propre à cette installation, qu'utilise le «\u202fSign in with Google\u202f» de l'application web. Créez-le dans Google Cloud Console → APIs & Services → Clients, de type Desktop app (aucune URI de redirection à enregistrer\u00a0: Google accepte http://localhost et http://127.0.0.1 sur n'importe quel port pour lui), et définissez son secret client comme secret perso GOOGLE_CLIENT_SECRET. Non défini\u00a0: la connexion Google est désactivée, et tout le reste fonctionne.",
  "For every workspace on this Mac: the command a dispatch runs in the ticket's repository to make its worktree (words split on spaces, no shell), with {branch} (required), {base}, {repo}, {slug} and {path} filled in. Its last stdout line is the worktree's path. Empty uses `git worktree add` under the worktree root; example: wt --no-cd {branch} {base}.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: la commande qu'un dispatch exécute dans le dépôt de la {t_ticket} pour créer son worktree (mots séparés par des espaces, sans shell), avec {branch} (obligatoire), {base}, {repo}, {slug} et {path} remplis. Sa dernière ligne de stdout est le chemin du worktree. Vide utilise `git worktree add` sous la racine des worktrees\u202f; exemple\u00a0: wt --no-cd {branch} {base}.",
  "For every workspace on this Mac: the next backup and the next stored secret are sealed to it. Empty: the public half of the backup identity file's key.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: la prochaine sauvegarde et le prochain secret stocké sont scellés avec elle. Vide\u00a0: la moitié publique de la clé du fichier d'identité de sauvegarde.",
  "For every workspace on this Mac: the next secret read and backup restore open with it.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: la prochaine lecture de secret et la prochaine restauration de sauvegarde s'ouvrent avec elle.",
  "For every workspace on this Mac: the omp marketplace Settings → Integrations → Marketplaces offers to add, as owner/repo, a git URL or a local path. Overlord's own plugins are in Les-Sherpas/overlord-plugins.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: la marketplace omp que Réglages → Intégrations → Marketplaces propose d'ajouter, sous la forme owner/repo, d'une URL git ou d'un chemin local. Les plugins d'Overlord se trouvent dans Les-Sherpas/overlord-plugins.",
  "For every workspace on this Mac: the workspace that holds the hourly `backup` schedule row, as its key. Unset, no backup is scheduled. A second host must not name the same target and workspace: its pruning would delete the other's backups. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: l'{t_workspace} qui porte la ligne de planification horaire `backup`, par sa clé. Non défini, aucune sauvegarde n'est planifiée. Un second hôte ne doit pas nommer la même cible et le même {t_workspace}\u00a0: son élagage supprimerait les sauvegardes de l'autre. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "For every workspace on this Mac: the workspace whose main session Vigie's notices go to (a scan report), and whose stop and `panel.section.todos` pause the scouts.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: l'{t_workspace} à la {t_main_session} duquel vont les avis de Vigie (le rapport qui clôt chaque {t_scan}), et dont l'arrêt et `panel.section.todos` mettent en pause les {t_scout_many}.",
  "For every workspace on this Mac: where Mimic, the gateway every model call goes through, answers: http://localhost:8787 on this Mac, https://<server> for a remote one.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: où répond Mimic, la passerelle par laquelle passe chaque appel de modèle\u00a0: http://localhost:8787 sur ce Mac, https://<server> pour un Mimic distant.",
  "For every workspace on this Mac: where Vigie, the service that holds the todos, answers: http://localhost:7381 on this Mac, https://<server> for a remote one.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: où répond Vigie, le service qui détient les {t_todo_many}\u00a0: http://localhost:7381 sur ce Mac, https://<server> pour un Vigie distant.",
  "For every workspace on this Mac: where the GitHub tokens overlordd hands its sessions come from. `account`: the signed-in `gh` account's own token, which lasts until revoked. `app`: short-lived installation tokens of the GitHub App registered in the state dir; refused while no App is registered. Applies at once, to the next token a session asks for: no restart, no session ends.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: d'où viennent les jetons GitHub qu'overlordd remet à ses {t_session_many}. `account`\u00a0: le jeton propre au compte `gh` connecté, valable jusqu'à révocation. `app`\u00a0: des jetons d'installation de courte durée de la GitHub App enregistrée dans le dossier d'état\u202f; refusé tant qu'aucune App n'est enregistrée. S'applique immédiatement, au prochain jeton demandé par une {t_session}\u00a0: pas de redémarrage, aucune {t_session} ne prend fin.",
  "For every workspace on this Mac: where the built-in puts a ticket's worktree, as <root>/<repository>/<slug>. Unused while a worktree command is set.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: où le mécanisme intégré place le worktree d'une {t_ticket}, sous la forme <root>/<repository>/<slug>. Inutilisé tant qu'une commande de worktree est définie.",
  "For every workspace on this Mac: where the next backup goes, as host:path.":
    "Pour tous les {t_workspace_many} de ce Mac\u00a0: où va la prochaine sauvegarde, sous la forme host:path.",
  "For every workspace on this host: the Unix socket of the server's Chrome (`overlord __browser-host`), such as /run/overlord-chrome/cdp.sock. Set: the roles allowed it drive that Chrome and the Browser page shows its tabs. Empty: there is no server browser. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Pour tous les {t_workspace_many} de cet hôte\u00a0: le socket Unix du Chrome du serveur (`overlord __browser-host`), par exemple /run/overlord-chrome/cdp.sock. Défini\u00a0: les rôles autorisés pilotent ce Chrome et la page Browser affiche ses onglets. Vide\u00a0: il n'y a pas de navigateur serveur. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  Français: "Français",
  GOOGLE_CLIENT_SECRET: "GOOGLE_CLIENT_SECRET",
  "GitHub accounts": "Comptes GitHub",
  "GitHub token source": "Source des jetons GitHub",
  "Globs of paths with no risk by themselves (docs, tests, styling), comma separated: a pull request touching only these is low-risk at any size. `*` stays in a directory, `**` crosses them, and a pattern without `/` matches a file name anywhere.":
    "Globs de chemins sans risque en eux-mêmes (docs, tests, styles), séparés par des virgules\u00a0: une pull request qui ne touche que ceux-ci est à faible risque quelle que soit sa taille. `*` reste dans un dossier, `**` les traverse, et un motif sans `/` correspond à un nom de fichier n'importe où.",
  "Globs of sensitive paths (auth, guards, merge, review, secrets, migrations, packaging…), comma separated, that keep a pull request waiting for its verdict whatever else it changes. A pattern without `/` matches a file name anywhere.":
    "Globs de chemins sensibles (auth, gardes, fusion, relecture, secrets, migrations, packaging…), séparés par des virgules, qui font attendre son verdict à une pull request quoi qu'elle change d'autre. Un motif sans `/` correspond à un nom de fichier n'importe où.",
  "Google OAuth client secret (host)": "Secret du client Google OAuth (hôte)",
  "Google OAuth client type": "Type de client Google OAuth",
  "Google addresses allowed to sign in": "Adresses Google autorisées à se connecter",
  "Google sign-in client id": "Identifiant client de la connexion Google",
  "Google sign-in is off: set this install's Google OAuth client id here and its secret as the GOOGLE_CLIENT_SECRET secret.":
    "La connexion Google est désactivée\u00a0: définissez ici l'identifiant du client Google OAuth de cette installation, et son secret comme secret GOOGLE_CLIENT_SECRET.",
  "Grace added on top of a tool call's own timeout before the call reads hung. 5 min. The timeouts review recommends 2 min: only the gap between a call's timeout and its result":
    "Marge ajoutée au délai propre d'un appel d'outil avant que l'appel soit jugé figé. 5 min. La revue des délais recommande 2 min\u00a0: seulement l'écart entre le délai d'un appel et son résultat",
  "Hibernate idle sessions after (minutes)":
    "Mettre en veille les {t_session_many} {t_idle_many} après (minutes)",
  Hindsight: "Hindsight",
  "Host runtime and deployment": "Exécution sur l'hôte et déploiement",
  "How long between a ticket's watcher runs. Shorter keeps progress fresher and calls the model more often.":
    "Intervalle entre deux exécutions du watcher d'une {t_ticket}. Plus court garde la progression plus fraîche et appelle le modèle plus souvent.",
  "How long overlord's land of a called slot may go without progress before the call expires, unless the orchestrator extends it. Each update of the branch restarts it.":
    "Durée pendant laquelle le land d'overlord d'un slot appelé peut rester sans progrès avant que l'appel n'expire, sauf si l'{t_orchestrator} le prolonge. Chaque mise à jour de la branche le relance.",
  "How many sessions run, how long they idle, and how reviewers and watchers are scheduled.":
    "Combien de {t_session_many} tournent, combien de temps elles restent {t_idle_many}, et comment les {t_reviewer_many} et les watchers sont planifiés.",
  "How often a page open on the panel checks for changes, rounded up to whole seconds.":
    "Fréquence à laquelle une page ouverte sur le panel vérifie les changements, arrondie à la seconde supérieure.",
  "How often every MCP server's auth is checked. 15 min. The timeouts review recommends 5 min: cheap and notices a dead token sooner":
    "Fréquence de vérification de l'authentification de chaque serveur MCP. 15 min. La revue des délais recommande 5 min\u00a0: peu coûteux, et repère plus tôt un jeton mort",
  "How often resuming the main session checks whether its turn has ended. 250 ms (keep)":
    "Fréquence à laquelle la reprise de la {t_main_session} vérifie si son tour est terminé. 250 ms (à conserver)",
  "How records are searched by meaning. Local (the default) runs a small model on the CPU, downloaded once; API sends every indexed text to Mimic's /v1/embeddings; Off uses keywords only. With no model or key, search falls back to keywords.":
    "Comment les enregistrements sont recherchés par le sens. Local (par défaut) exécute un petit modèle sur le CPU, téléchargé une fois\u202f; API envoie chaque texte indexé au /v1/embeddings de Mimic\u202f; Désactivé n'utilise que les mots-clés. Sans modèle ni clé, la recherche se rabat sur les mots-clés.",
  "How workspace talks to the collector. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Comment l'{t_workspace} parle au collecteur. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "Hung session: seconds without growth before a session reads hung":
    "{T_session} figée\u00a0: secondes sans croissance avant qu'une {t_session} soit jugée figée",
  "Idle nudge: minutes before an idle session is nudged":
    "Relance d'inactivité\u00a0: minutes avant qu'une {t_session} {t_idle} soit relancée",
  "In-process keyword and meaning search over this workspace's own records":
    "Recherche par mots-clés et par sens, dans le processus, sur les propres enregistrements de cet {t_workspace}",
  "Inbox retention: days of Vigie deliveries kept":
    "Rétention de l'Inbox\u00a0: jours de livraisons Vigie conservés",
  "Incident window: seconds a provider error counts as live":
    "Fenêtre d'incident\u00a0: secondes pendant lesquelles une erreur de fournisseur compte comme active",
  "Integrations and plugins": "Intégrations et plugins",
  "Internal notices in the chat": "Avis internes dans le chat",
  Key: "Clé",
  "Keyword search only": "Recherche par mots-clés uniquement",
  "Land past the base branch policy (skips code-owner review)":
    "Faire atterrir au-delà de la politique de la branche de base (saute la relecture des code owners)",
  "Lavish artifacts are kept this long.": "Les artefacts lavish sont conservés ce délai.",
  "Le panel en français": "Le panel en français",
  Local: "Local",
  "Log lines are free text: error messages, paths and whatever a provider or a tool answered. On, they leave this Mac as written.":
    "Les lignes de journal sont du texte libre\u00a0: messages d'erreur, chemins et tout ce qu'un fournisseur ou un outil a répondu. Activé, elles quittent ce Mac telles quelles.",
  "Longest an MCP reload waits on one busy session's turn. 15 min, then retry later":
    "Durée maximale pendant laquelle un rechargement MCP attend le tour d'une {t_session} occupée. 15 min, puis nouvel essai plus tard",
  "MCP auth check: seconds between two checks of every server's auth":
    "Vérification de l'auth MCP\u00a0: secondes entre deux vérifications de l'authentification de chaque serveur",
  "MCP reload limit: seconds to wait on one busy session's turn":
    "Limite de rechargement MCP\u00a0: secondes d'attente du tour d'une {t_session} occupée",
  "MCP servers of the documentalists": "Serveurs MCP des {t_documentalist_many}",
  "MCP servers of the main session": "Serveurs MCP de la {t_main_session}",
  "MCP servers of the orchestrator": "Serveurs MCP de l'{t_orchestrator}",
  "MCP servers of the reviewers": "Serveurs MCP des {t_reviewer_many}",
  "MCP servers of the sessions": "Serveurs MCP des {t_session_many}",
  "Main CI watch: repository": "Surveillance de la CI de main\u00a0: dépôt",
  Memory: "Mémoire",
  "Memory: API embedding model": "Mémoire\u00a0: modèle d'embeddings de l'API",
  "Memory: embeddings": "Mémoire\u00a0: embeddings",
  "Memory: index the session transcripts":
    "Mémoire\u00a0: indexer les transcriptions des {t_session_many}",
  "Memory: rerank the best hits": "Mémoire\u00a0: reclasser les meilleurs résultats",
  "Merge before the review: allowed paths": "Fusion avant la relecture\u00a0: chemins autorisés",
  "Merge before the review: changed lines": "Fusion avant la relecture\u00a0: lignes modifiées",
  "Merge before the review: protected paths": "Fusion avant la relecture\u00a0: chemins protégés",
  "Merge before the review: repos": "Fusion avant la relecture\u00a0: dépôts",
  "Merging and GitHub": "Fusion et GitHub",
  "Mimic address": "Adresse de Mimic",
  "Mimic address for nodes": "Adresse de Mimic pour les nœuds",
  "Mimic key": "Clé Mimic",
  "Mimic's /v1/embeddings": "/v1/embeddings de Mimic",
  "Minutes a documentalist stays open while its session is idle":
    "Minutes pendant lesquelles une {t_documentalist} reste ouverte tant que sa {t_session} est {t_idle}",
  "Minutes a land may go without progress":
    "Minutes pendant lesquelles un land peut rester sans progrès",
  "Model that orders build and test commands":
    "Modèle qui classe les commandes de build et de test",
  "Models and providers": "Modèles et fournisseurs",
  NTFY_TOKEN: "NTFY_TOKEN",
  Names: "Noms",
  "Never: a pull request the base branch policy blocks waits until the policy is met.":
    "Jamais\u00a0: une pull request bloquée par la politique de la branche de base attend que la politique soit satisfaite.",
  "Never: the guard refuses a push to a protected branch, and a pull request is the only way in.":
    "Jamais\u00a0: la garde refuse un push vers une branche protégée, et une pull request est le seul chemin.",
  No: "Non",
  "No key file at this path and no backup recipient, so no secret can be stored or read: create the key pair here with `age-keygen -o`, or set backup.recipient.":
    "Aucun fichier de clé à ce chemin et aucun destinataire de sauvegarde\u00a0: aucun secret ne peut être stocké ni lu. Créez la paire de clés ici avec `age-keygen -o`, ou définissez backup.recipient.",
  "No memory: nothing indexed, nothing recalled":
    "Pas de mémoire\u00a0: rien n'est indexé, rien n'est rappelé",
  "No slot is called: each waits for you.": "Aucun slot n'est appelé\u00a0: chacun vous attend.",
  "No turn red: seconds before the main session is told":
    "Rouge sans tour\u00a0: secondes avant que la {t_main_session} soit informée",
  "No turn: seconds before a ticket reads assigned-no-turn":
    "Sans tour\u00a0: secondes avant qu'une {t_ticket} soit lue assigned-no-turn",
  "Node names, comma-separated: a credential grant goes to the first of them that is online and can grant the password manager asked for, then to any other such node by id. Empty: by node id alone.":
    "Noms de nœuds, séparés par des virgules\u00a0: une autorisation d'identifiants va au premier d'entre eux qui est en ligne et peut accorder le gestionnaire de mots de passe demandé, puis à tout autre nœud de ce type par identifiant. Vide\u00a0: par identifiant de nœud seulement.",
  "Nodes and hosts": "Nœuds et hôtes",
  "Nodes: generated content a replica leaves behind":
    "Nœuds\u00a0: contenu généré qu'une réplique laisse de côté",
  "Nodes: least free disk to take work (GiB)":
    "Nœuds\u00a0: espace disque libre minimal pour prendre du travail (Gio)",
  "Nodes: minutes over which a task runs on the server":
    "Nœuds\u00a0: minutes au-delà desquelles une {t_ticket} s'exécute sur le serveur",
  "Nodes: where a vault grant goes first": "Nœuds\u00a0: où va d'abord une autorisation de coffre",
  "Not set.": "Non défini.",
  "Not set: Mimic's key, as Mimic gave it. Without it no model call can be made.":
    "Non définie\u00a0: la clé de Mimic, telle que Mimic l'a donnée. Sans elle, aucun appel de modèle n'est possible.",
  "Not set: the service token `vigie init` printed. Without it nothing reaches Vigie.":
    "Non défini\u00a0: le jeton de service affiché par `vigie init`. Sans lui, rien n'atteint Vigie.",
  "Not set: the webhook key `vigie init` printed. Without it Vigie's webhooks are refused and no event is signed.":
    "Non définie\u00a0: la clé de webhook affichée par `vigie init`. Sans elle, les webhooks de Vigie sont refusés et aucun événement n'est signé.",
  "Note lifetime: days a Keep in mind note with no condition lives":
    "Durée de vie des notes\u00a0: jours de vie d'une note Keep in mind sans condition",
  "Nudge window: minutes between two nudges of one session":
    "Fenêtre de relance\u00a0: minutes entre deux relances d'une même {t_session}",
  "Nudged ticket: seconds idle before its session is mailed once":
    "{T_ticket} relancée\u00a0: secondes d'inactivité avant que sa {t_session} reçoive un courrier une fois",
  OTEL_EXPORTER_OTLP_HEADERS: "OTEL_EXPORTER_OTLP_HEADERS",
  "OTLP endpoint": "Point de terminaison OTLP",
  "OTLP protocol": "Protocole OTLP",
  Off: "Désactivé",
  "Off (the default) hides the Progress column of the tasks table and the Progress row of a task's panel. On shows the watcher's progress bar and its confidence.":
    "Désactivé (par défaut) masque la colonne de progression du tableau des {t_ticket_many} et la ligne de progression du volet d'une {t_ticket}. Activé affiche la barre de progression du watcher et sa confiance.",
  "Off (the default): only tickets, their notes and Keep in mind pins are indexed. On: each message a session wrote or was sent is indexed too, at each ticket close and by `overlord memory init`.":
    "Désactivé (par défaut)\u00a0: seules les {t_ticket_many}, leurs notes et les {t_pin_many} Keep in mind sont indexées. Activé\u00a0: chaque message écrit par une {t_session} ou qui lui a été envoyé est aussi indexé, à chaque clôture de {t_ticket} et par `overlord memory init`.",
  "Off hides the Inbox's todos and pauses every scout: no scan starts, and one already running sends nothing. On resumes them where they left off. Only while Vigie is on (Settings → Integrations).":
    "Désactivé masque les {t_todo_many} de l'Inbox et met en pause chaque {t_scout}\u00a0: aucun {t_scan} ne démarre, et celui déjà en cours n'envoie rien. Activé les reprend là où ils s'étaient arrêtés. Seulement tant que Vigie est activé (Réglages → Intégrations).",
  "Off hides the workspace jobs' pins under the Inbox and the main session's in the Brief.":
    "Désactivé masque les {t_pin_many} des jobs de l'{t_workspace} sous l'Inbox, et celles de la {t_main_session} dans le Brief.",
  "Off hides them on their page; the schedules and jobs keep running.":
    "Désactivé les masque sur leur page\u202f; les planifications et les jobs continuent de tourner.",
  "Off: no plugin tab opens in this workspace; the plugins stay installed for sessions.":
    "Désactivé\u00a0: aucun onglet de plugin ne s'ouvre dans cet {t_workspace}\u202f; les plugins restent installés pour les {t_session_many}.",
  On: "Activé",
  "On (the default): a small local model reorders the best hits, downloaded once by `overlord memory init`. Without it, recall keeps the keyword and meaning order.":
    "Activé (par défaut)\u00a0: un petit modèle local réordonne les meilleurs résultats, téléchargé une fois par `overlord memory init`. Sans lui, le rappel garde l'ordre des mots-clés et du sens.",
  "On (the default): each ticket a session is on gets a watcher that reads its conversation at the interval below and keeps its progress state. Off: watchers stop; the panel keeps the last state, stale.":
    "Activé (par défaut)\u00a0: chaque {t_ticket} sur laquelle travaille une {t_session} reçoit un watcher qui lit sa conversation à l'intervalle ci-dessous et tient son état de progression. Désactivé\u00a0: les watchers s'arrêtent\u202f; le panel garde le dernier état, périmé.",
  "On (the default): the chat's contents and minimap title each message with a few words a model writes once. Off: they show the message's first sentence, cut short.":
    "Activé (par défaut)\u00a0: la table des matières et la minicarte du chat titrent chaque message de quelques mots écrits une fois par un modèle. Désactivé\u00a0: elles affichent la première phrase du message, tronquée.",
  "On: a session's chat also shows what its harness tells it (messages from other sessions, a background job's end). Off (the default): only the conversation and your /skill commands. An open chat applies a change on reload.":
    "Activé\u00a0: le chat d'une {t_session} montre aussi ce que lui dit son harnais (messages d'autres {t_session_many}, fin d'un travail de fond). Désactivé (par défaut)\u00a0: seulement la conversation et vos commandes /skill. Un chat ouvert applique un changement au rechargement.",
  "On: every five minutes, Mimic is asked about Anthropic rate limits, read-only. After three failed tries in a row, the rate-limit task says Mimic is unavailable.":
    "Activé\u00a0: toutes les cinq minutes, Mimic est interrogé sur les limites de débit Anthropic, en lecture seule. Après trois échecs d'affilée, la {t_ticket} des limites de débit indique que Mimic est indisponible.",
  "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts.":
    "Activé\u00a0: ses {t_session_many} pilotent le Chrome du serveur, qui reste connecté d'une {t_session} à l'autre, via l'outil browser d'omp\u202f; vous observez ses onglets et en prenez le contrôle dans la page Browser. Désactivé\u00a0: elles ne l'ont pas. Prend effet au démarrage d'une {t_session}.",
  "On: refused, always. Ask every time: refused until the user says yes to that branch for that session, which its push spends. Ask once until revoked: one yes covers the branch until it lapses (the window below) or is revoked. Ask once: the same, never lapsing. Off: any plain push goes through, and each is recorded. A session asks with `merge push request`; the main session gives the yes on your word. A force push and a branch deletion stay refused at every level.":
    "Activé\u00a0: refusé, toujours. Demander à chaque fois\u00a0: refusé jusqu'à ce que l'utilisateur dise oui pour cette branche et cette {t_session}, oui que son push consomme. Demander une fois, jusqu'à révocation\u00a0: un oui couvre la branche jusqu'à son expiration (la fenêtre ci-dessous) ou sa révocation. Demander une fois\u00a0: pareil, sans expiration. Désactivé\u00a0: tout push simple passe, et chacun est enregistré. Une {t_session} demande avec `merge push request`\u202f; la {t_main_session} donne le oui sur votre parole. Un push forcé et une suppression de branche restent refusés à tous les niveaux.",
  "Only after the user says yes to that pull request, and that yes is spent on its merge.":
    "Seulement après que l'utilisateur a dit oui à cette pull request, et ce oui est consommé par sa fusion.",
  "OpenTelemetry export": "Export OpenTelemetry",
  "Other machines that run sessions: where work goes, what they replicate, how they approve.":
    "Autres machines qui exécutent des {t_session_many}\u00a0: où va le travail, ce qu'elles répliquent, comment elles approuvent.",
  "Overlord lands any blocked pull request past the policy, as the user would; the ticket records the skipped review.":
    "Overlord fait atterrir toute pull request bloquée au-delà de la politique, comme le ferait l'utilisateur\u202f; la {t_ticket} enregistre la relecture sautée.",
  POSTHOG_PROJECT_TOKEN: "POSTHOG_PROJECT_TOKEN",
  "Panel and workspace display": "Affichage du panel et de l'{t_workspace}",
  "Panel language": "Langue du panel",
  "Paths, ports, daemon limits and container variables an operator sets once.":
    "Chemins, ports, limites du démon et variables de conteneur qu'un opérateur définit une fois.",
  "Plugin dev folders": "Dossiers de plugins en développement",
  "Plugin marketplace": "Marketplace de plugins",
  "Processing queue": "File de traitement",
  "Processing queue capacity": "Capacité de la file de traitement",
  "Pull request note lifetime: days a note ending on a pull request lives":
    "Durée de vie des notes de pull request\u00a0: jours de vie d'une note qui se termine sur une pull request",
  "Push ask once until revoked: minutes a yes lasts":
    "Push, demander une fois jusqu'à révocation\u00a0: minutes de validité d'un oui",
  "Queue wait: seconds a run waits for room before it runs at once":
    "Attente en file\u00a0: secondes qu'une exécution attend de la place avant de s'exécuter immédiatement",
  "Read by each ticket's watcher while a session is on the ticket, at every run (every 30 s by default: Sessions › Watchers: seconds between runs). The stored state, the new turns, and the fields of the ticket state the watcher answers. A template: keep its required placeholders. Read at each use: the next one runs it.":
    "Lu par le watcher de chaque {t_ticket} tant qu'une {t_session} travaille dessus, à chaque exécution (toutes les 30 s par défaut\u00a0: {T_session_many} › Watchers\u00a0: secondes entre deux exécutions). L'état stocké, les nouveaux tours et les champs de l'état de la {t_ticket} auxquels le watcher répond. Un modèle\u00a0: gardez ses placeholders obligatoires. Lu à chaque utilisation\u00a0: la suivante l'applique.",
  "Read by the `voice` tool, which every session calls before it speaks, writes or drafts in the user's name, and sent to Vigie with each reply draft, follow-up draft and follow-up acknowledgement it writes. How the user writes: tone, language, formality, sign-off, what never to say. The `voice` tool prints it after a few fixed rules. Read at each use: the next one runs it.":
    "Lu par l'outil `voice`, que chaque {t_session} appelle avant de parler, d'écrire ou de rédiger au nom de l'utilisateur, et envoyé à Vigie avec chaque brouillon de réponse, brouillon de relance et accusé de relance qu'il écrit. Comment l'utilisateur écrit\u00a0: ton, langue, formalité, formule de fin, ce qu'il ne faut jamais dire. L'outil `voice` l'affiche après quelques règles fixes. Lu à chaque utilisation\u00a0: la suivante l'applique.",
  "Read by the processing queue's footprint analysis, when a repository's command-defining files changed since they were last ranked. The prompt that ranks a repository's commands by the CPU and RAM they take. The reply's tab-separated line format is read back: keep it. Read at each use: the next one runs it.":
    "Lu par l'analyse d'empreinte de la file de traitement, quand les fichiers qui définissent les commandes d'un dépôt ont changé depuis leur dernier classement. Le prompt qui classe les commandes d'un dépôt selon le CPU et la RAM qu'elles prennent. Le format de ligne séparé par des tabulations de la réponse est relu\u00a0: gardez-le. Lu à chaque utilisation\u00a0: la suivante l'applique.",
  "Read when the chat navigator beside a chat lists messages it has no title for yet, 25 messages per model call. The prompt that titles a batch of a chat's messages: a few words each, written once and kept. The reply's JSON object, id to title, is read back: keep it. A template: keep its required placeholders. Read at each use: the next one runs it.":
    "Lu quand le navigateur de chat à côté d'un chat liste des messages qui n'ont pas encore de titre, 25 messages par appel de modèle. Le prompt qui titre un lot de messages d'un chat\u00a0: quelques mots chacun, écrits une fois et conservés. L'objet JSON de la réponse, id vers titre, est relu\u00a0: gardez-le. Un modèle\u00a0: gardez ses placeholders obligatoires. Lu à chaque utilisation\u00a0: la suivante l'applique.",
  "Red CI left alone: minutes before its session is nudged":
    "CI rouge laissée telle quelle\u00a0: minutes avant que sa {t_session} soit relancée",
  "Refresh interval (milliseconds)": "Intervalle de rafraîchissement (millisecondes)",
  "Refused until the user says yes to that branch for that session, and that yes is spent on its push.":
    "Refusé jusqu'à ce que l'utilisateur dise oui pour cette branche et cette {t_session}, et ce oui est consommé par son push.",
  "Release poll: seconds the cached newest release may grow old":
    "Interrogation des versions\u00a0: secondes avant que la dernière version en cache ne soit trop vieille",
  "Replaces the CPU and RAM capacity the processing queue measures on this host. Set OVERLORD_PROCESSES_CAPACITY in overlordd.json (or overlordd's environment); the page cannot change it.":
    "Remplace la capacité CPU et RAM que la file de traitement mesure sur cet hôte. Définissez OVERLORD_PROCESSES_CAPACITY dans overlordd.json (ou l'environnement d'overlordd)\u202f; la page ne peut pas la changer.",
  "Repos whose low-risk pull requests may merge before their review verdict (`owner/repo`, comma separated; `*` for every repository that deploys nothing; empty for none). The review still runs, and a later `changes` verdict opens a follow-up task.":
    "Dépôts dont les pull requests à faible risque peuvent fusionner avant le verdict de leur relecture (`owner/repo`, séparés par des virgules\u202f; `*` pour tout dépôt qui ne déploie rien\u202f; vide pour aucun). La relecture a quand même lieu, et un verdict `changes` ultérieur ouvre une {t_ticket} de suivi.",
  "Repos whose pull requests land through écluse, the merge queue (`owner/repo`, comma separated; empty for none). A callable slot of one is queued in écluse instead of called; `merge_call` refuses it and the land never merges it. Name a repo here only once écluse serves it and its ruleset lets only écluse update the base.":
    "Dépôts dont les pull requests atterrissent via écluse, la file de fusion (`owner/repo`, séparés par des virgules\u202f; vide pour aucun). Un slot appelable de l'un d'eux est mis en file dans écluse au lieu d'être appelé\u202f; `merge_call` le refuse et le land ne le fusionne jamais. Ne nommez un dépôt ici qu'une fois qu'écluse le sert et que son ruleset ne laisse qu'écluse mettre à jour la base.",
  "Repos écluse lands": "Dépôts qu'écluse fait atterrir",
  "Repositories whose merge deploys": "Dépôts dont la fusion déploie",
  "Resume settle poll: milliseconds between two looks at the turn":
    "Interrogation de stabilisation de la reprise\u00a0: millisecondes entre deux regards sur le tour",
  "Resume settle: seconds a resume waits for the running turn to end":
    "Stabilisation de la reprise\u00a0: secondes qu'une reprise attend la fin du tour en cours",
  "Retry spacing after a failed spawn while a review is already waiting past queue-minutes. 60 s (keep)":
    "Espacement des essais après un démarrage échoué alors qu'une relecture attend déjà au-delà de queue-minutes. 60 s (à conserver)",
  "Reviewer idle on a review: minutes before the nudge":
    "{T_reviewer} sans activité sur une relecture\u00a0: minutes avant la relance",
  "Reviewer queue: minutes before the report":
    "File des {t_reviewer_many}\u00a0: minutes avant le signalement",
  "Reviewer working on one review: minutes before the nudge":
    "{T_reviewer} au travail sur une relecture\u00a0: minutes avant la relance",
  "Reviewers are started or retired to keep this many; a busy one finishes its review first. Each review goes to the least busy one.":
    "Des {t_reviewer_many} sont démarrés ou retirés pour en garder ce nombre\u202f; un {t_reviewer} occupé termine d'abord sa relecture. Chaque relecture va au moins occupé.",
  "Reviewers in the pool": "{T_reviewer_many} dans le pool",
  "Roles: what each session starts with": "Rôles\u00a0: ce avec quoi chaque {t_session} démarre",
  "Run ceiling: seconds the longest run_process run may take":
    "Plafond d'exécution\u00a0: secondes que peut durer la plus longue exécution run_process",
  "Run time: seconds a run_process command may take":
    "Durée d'exécution\u00a0: secondes que peut durer une commande run_process",
  SCOUT_SLACK_USER_TOKEN: "SCOUT_SLACK_USER_TOKEN",
  "Same slot idle this long: the main session gets a Keep in mind pin. 15 min: past the nudge, the pin is your escalation":
    "Même slot sans activité pendant ce délai\u00a0: la {t_main_session} reçoit une {t_pin} Keep in mind. 15 min\u00a0: après la relance, la {t_pin} est votre escalade",
  "Schedules: model": "Planifications\u00a0: modèle",
  "Secret cooldown: seconds between two applied secret changes":
    "Délai entre secrets\u00a0: secondes entre deux changements de secret appliqués",
  "Security, sign-in and secrets": "Sécurité, connexion et secrets",
  "Server browser of the documentalists": "Navigateur serveur des {t_documentalist_many}",
  "Server browser of the main session": "Navigateur serveur de la {t_main_session}",
  "Server browser of the orchestrator": "Navigateur serveur de l'{t_orchestrator}",
  "Server browser of the reviewers": "Navigateur serveur des {t_reviewer_many}",
  "Server browser of the sessions": "Navigateur serveur des {t_session_many}",
  "Server browser port": "Port du navigateur serveur",
  "Server browser socket": "Socket du navigateur serveur",
  "Service name": "Nom du service",
  "Session pool and lifecycle": "Pool et cycle de vie des {t_session_many}",
  "Show Pinned": "Afficher {T_pinned_many}",
  "Show Progress": "Afficher la progression",
  "Show Roles & jobs": "Afficher {T_special_roles_many}",
  "Show Todos": "Afficher {T_todo_many}",
  "Show plugin tabs in the dock": "Afficher les onglets de plugins dans le dock",
  "Skills of the documentalists": "Skills des {t_documentalist_many}",
  "Skills of the main session": "Skills de la {t_main_session}",
  "Skills of the orchestrator": "Skills de l'{t_orchestrator}",
  "Skills of the reviewers": "Skills des {t_reviewer_many}",
  "Skills of the sessions": "Skills des {t_session_many}",
  "Spawn backoff: seconds a reviewer slot waits after a failed spawn":
    "Délai après échec de démarrage\u00a0: secondes qu'un emplacement de {t_reviewer} attend après un démarrage échoué",
  "Stale main CI: seconds before a commit with no status counts as no pipeline":
    "CI de main périmée\u00a0: secondes avant qu'un commit sans statut compte comme sans pipeline",
  "Stalled run: minutes idle and silent before it reads hung":
    "Exécution à l'arrêt\u00a0: minutes sans activité ni sortie avant d'être jugée figée",
  "Stalled session: minutes working with nothing to show":
    "{T_session} à l'arrêt\u00a0: minutes de travail sans rien à montrer",
  "Stalled ticket: seconds with no activity before it is a stall":
    "{T_ticket} à l'arrêt\u00a0: secondes sans activité avant d'être à l'arrêt",
  "Stalled wait: seconds a declared wait may stay open":
    "Attente à l'arrêt\u00a0: secondes pendant lesquelles une attente déclarée peut rester ouverte",
  "Stalled: minutes before the one reminder": "À l'arrêt\u00a0: minutes avant l'unique rappel",
  "Starved backoff: seconds between retries while a review waits":
    "Délai en cas de famine\u00a0: secondes entre deux essais tant qu'une relecture attend",
  "Stuck waiting to merge: minutes before the main session hears":
    "Bloqué en attente de fusion\u00a0: minutes avant que la {t_main_session} soit informée",
  "Suggest retiring a session idle for (minutes)":
    "Suggérer de retirer une {t_session} {t_idle} depuis (minutes)",
  "Supervision: stalls and nudges": "Supervision\u00a0: arrêts et relances",
  "Task prompts": "Prompts des {t_ticket_many}",
  "The GitHub owners whose pull request titles must be Conventional Commit headers (`type(scope): description`), comma separated: a squash merge into their repositories is refused otherwise. Unset, squash merges are refused until it is set; set it empty for none.":
    "Les propriétaires GitHub dont les titres de pull request doivent être des en-têtes Conventional Commit (`type(scope): description`), séparés par des virgules\u00a0: sinon, un squash merge dans leurs dépôts est refusé. Non défini, les squash merges sont refusés jusqu'à ce qu'il le soit\u202f; laissez-le vide pour aucun.",
  "The Google OAuth client secret, read only while the GOOGLE_CLIENT_SECRET secret is not set. Set OVERLORD_GOOGLE_CLIENT_SECRET in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Le secret du client Google OAuth, lu seulement tant que le secret GOOGLE_CLIENT_SECRET n'est pas défini. Définissez OVERLORD_GOOGLE_CLIENT_SECRET dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas le changer.",
  "The Google addresses allowed to sign in to the panel; empty lists nobody, so sign-in stays off. Set OVERLORD_AUTH_ALLOW in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Les adresses Google autorisées à se connecter au panel\u202f; vide n'en liste aucune, et la connexion reste donc désactivée. Définissez OVERLORD_AUTH_ALLOW dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas les changer.",
  "The `## ` title a step added from the Chantiers card goes under when you pick no other chantier; the heading is added to the file when it is missing.":
    "Le titre `## ` sous lequel va une étape ajoutée depuis la carte Chantiers quand vous ne choisissez aucun autre chantier\u202f; le titre est ajouté au fichier s'il manque.",
  "The `gh` account that reads and merges each owner's repositories, as `owner=account` pairs, comma separated (`acme=octocat,widgets=hubot`; owners in any case). An owner not listed uses the active `gh` account.":
    "Le compte `gh` qui lit et fusionne les dépôts de chaque propriétaire, sous forme de paires `owner=account`, séparées par des virgules (`acme=octocat,widgets=hubot`\u202f; propriétaires en casse libre). Un propriétaire absent de la liste utilise le compte `gh` actif.",
  "The address the API listens on: 127.0.0.1 unless set (the docker image sets 0.0.0.0). Set OVERLORD_API_HOST in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "L'adresse d'écoute de l'API\u00a0: 127.0.0.1 sauf si elle est définie (l'image docker définit 0.0.0.0). Définissez OVERLORD_API_HOST dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas la changer.",
  "The browser origins overlordd accepts; the first is the web app (CORS and the sign-in redirect). Set OVERLORD_WEB_ORIGINS in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Les origines de navigateur qu'overlordd accepte\u202f; la première est l'application web (CORS et redirection de connexion). Définissez OVERLORD_WEB_ORIGINS dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas les changer.",
  "The cached newest release is re-read from GitHub only when older than this: a new release can go unnoticed this long. 1 h: a release noticed an hour late costs nothing":
    "La dernière version en cache n'est relue sur GitHub que lorsqu'elle est plus ancienne que ce délai\u00a0: une nouvelle version peut passer inaperçue aussi longtemps. 1 h\u00a0: une version remarquée avec une heure de retard ne coûte rien",
  "The dashboard's Weekly card lists the chantiers in progress and the steps done in a week, by their ` · fait 17/12`. A week runs from this day to the same day a week later: a step done on that day counts in the week that ends on it, so the week shown on the day of your weekly is the one just finished.":
    "La carte Weekly du tableau de bord liste les chantiers en cours et les étapes faites dans une semaine, d'après leur ` · fait 17/12`. Une semaine va de ce jour au même jour la semaine suivante\u00a0: une étape faite ce jour-là compte dans la semaine qui se termine ce jour-là, donc la semaine affichée le jour de votre point hebdomadaire est celle qui vient de finir.",
  "The directory of the web bundle overlordd serves; unset, the one installed beside overlord. Set OVERLORD_WEB_DIST in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Le dossier du bundle web servi par overlordd\u202f; non défini, celui installé à côté d'overlord. Définissez OVERLORD_WEB_DIST dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas le changer.",
  "The language of the panel's own text: menus, pages, buttons, settings, dates. One language holds in every workspace. Prompts and rules sent to sessions stay in English.":
    "La langue des textes propres au panel\u00a0: menus, pages, boutons, réglages, dates. Une seule langue vaut pour tous les {t_workspace_many}. Les prompts et les règles envoyés aux {t_session_many} restent en anglais.",
  "The link setup shows to whoever hands out a Mimic address and key. Set OVERLORD_ADMIN_CONTACT in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Le lien que la configuration montre à quiconque distribue une adresse et une clé Mimic. Définissez OVERLORD_ADMIN_CONTACT dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas le changer.",
  "The longest a main-session resume waits for its running turn to end before giving up. 10 min: past that the turn is the problem":
    "Durée maximale pendant laquelle une reprise de la {t_main_session} attend la fin de son tour en cours avant d'abandonner. 10 min\u00a0: au-delà, c'est le tour le problème",
  "The loopback port sessions' omp attaches to for the server browser; nothing outside this host reaches it. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Le port loopback auquel l'omp des {t_session_many} se connecte pour le navigateur serveur\u202f; rien hors de cet hôte ne l'atteint. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "The model every ticket's watcher reads with, through Mimic; empty uses the default. It must support tool calls.":
    "Le modèle avec lequel lit le watcher de chaque {t_ticket}, via Mimic\u202f; vide utilise celui par défaut. Il doit prendre en charge les appels d'outils.",
  "The model id asked of Mimic's /v1/embeddings; empty uses Mimic's bundled model. Changing it embeds the workspace's records again at the next index pass.":
    "L'identifiant du modèle demandé au /v1/embeddings de Mimic\u202f; vide utilise le modèle intégré à Mimic. Le changer réindexe les enregistrements de l'{t_workspace} au prochain passage d'indexation.",
  'The model that reads a schedule written in words ("every weekday at 9am") as a crontab expression; empty uses the built-in cheap default. A text that is already cron skips it.':
    "Le modèle qui lit une planification écrite en mots («\u202fevery weekday at 9am\u202f») comme une expression crontab\u202f; vide utilise le modèle économique intégré par défaut. Un texte déjà au format cron s'en passe.",
  "The model that writes the chat navigator's titles; empty uses the built-in cheap default. Changing it titles only new messages.":
    "Le modèle qui écrit les titres du navigateur de chat\u202f; vide utilise le modèle économique intégré par défaut. Le changer ne titre que les nouveaux messages.",
  "The orchestrator asks you before calling each slot, with its pull request, base and whether it deploys, and calls it only on your yes.":
    "L'{t_orchestrator} vous demande avant d'appeler chaque slot, avec sa pull request, sa base et s'il déploie, et ne l'appelle que sur votre oui.",
  "The orchestrator calls a ready merge slot, for any repository and base.":
    "L'{t_orchestrator} appelle un slot de fusion prêt, pour tout dépôt et toute base.",
  "The panel and notices show it at once.": "Le panel et les avis l'affichent immédiatement.",
  "The panel in English": "Le panel en anglais",
  "The panel shows it on its next read.": "Le panel l'affiche à sa prochaine lecture.",
  "The remote Hindsight bank named by the hindsight MCP server":
    "La banque Hindsight distante nommée par le serveur MCP hindsight",
  "The repositories (`owner/repo`, or `owner/*` for every repository of an owner), comma separated, whose merge deploys or applies to machines: such a merge never goes ahead of its review, and the question under `ask` says it deploys. Empty: none.":
    "Les dépôts (`owner/repo`, ou `owner/*` pour tous les dépôts d'un propriétaire), séparés par des virgules, dont la fusion déploie ou s'applique à des machines\u00a0: une telle fusion ne passe jamais avant sa relecture, et la question posée sous `ask` indique qu'elle déploie. Vide\u00a0: aucun.",
  "The repository (`owner/name`) whose main branch overlordd watches on GitHub Actions: a red head has its run restarted once, then opens a fix ticket working in this repository's clone. A head red only in the release workflow, on a release commit whose GitHub Release already exists, is no failure. Empty: no watch.":
    "Le dépôt (`owner/name`) dont overlordd surveille la branche main sur GitHub Actions\u00a0: une tête rouge voit son run relancé une fois, puis ouvre une {t_ticket} de correction qui travaille dans le clone de ce dépôt. Une tête rouge seulement dans le workflow de release, sur un commit de release dont la GitHub Release existe déjà, n'est pas un échec. Vide\u00a0: aucune surveillance.",
  "The same no-turn ticket turns red, and the main session is told, at this age. 10 min: red after twice the warning":
    "La même {t_ticket} sans tour passe au rouge, et la {t_main_session} en est informée, à cet âge. 10 min\u00a0: rouge après deux fois l'avertissement",
  "The service name on everything sent. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Le nom du service sur tout ce qui est envoyé. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "The share of the week left after the next reset":
    "La part de la semaine restante après la prochaine réinitialisation",
  "The share of traces kept, from 0 to 1. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "La part des traces conservées, de 0 à 1. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "The words the whole workspace speaks.": "Les mots que parle tout l'{t_workspace}.",
  "The workspace memory: backend, embeddings, what is indexed.":
    "La mémoire de l'{t_workspace}\u00a0: backend, embeddings, ce qui est indexé.",
  "Ticket worktree command": "Commande de worktree des {t_ticket_many}",
  "Ticket worktree root": "Racine des worktrees des {t_ticket_many}",
  "Todos from Vigie": "{T_todo_many} de Vigie",
  "Tool call grace: seconds after a call's own timeout before it reads hung":
    "Marge des appels d'outil\u00a0: secondes après le délai propre d'un appel avant qu'il soit jugé figé",
  "Trace sample ratio": "Taux d'échantillonnage des traces",
  "Upgrade no result: seconds before a silent handoff reads failed":
    "Mise à niveau sans résultat\u00a0: secondes avant qu'une passation silencieuse soit jugée en échec",
  "Usage bar: next reset as":
    "Barre d'utilisation\u00a0: prochaine réinitialisation affichée comme",
  "Vigie address": "Adresse de Vigie",
  "Vigie home workspace": "{T_workspace} d'attache de Vigie",
  "Vigie inbox rows are kept this long.": "Les lignes de l'inbox Vigie sont conservées ce délai.",
  "Vigie token": "Jeton Vigie",
  "Vigie webhook key": "Clé de webhook Vigie",
  "Vigie, plugins and marketplaces, MCP logins, the server browser, ecluse.":
    "Vigie, plugins et marketplaces, connexions MCP, le navigateur serveur, ecluse.",
  Vocabulary: "Vocabulaire",
  Voice: "Voix",
  "Wait reminder: minutes before the main session hears of a wait on its answer":
    "Rappel d'attente\u00a0: minutes avant que la {t_main_session} soit informée d'une attente de sa réponse",
  "Watch Anthropic rate limits through Mimic":
    "Surveiller les limites de débit Anthropic via Mimic",
  "Watch open tickets": "Surveiller les {t_ticket_many} {t_state_ticket_open_many}",
  "Watcher history older than this is pruned.":
    "L'historique des watchers plus ancien que ce délai est élagué.",
  "Watcher history: days of history kept":
    "Historique des watchers\u00a0: jours d'historique conservés",
  "Watcher state": "État du watcher",
  "Watchers: model": "Watchers\u00a0: modèle",
  "Watchers: seconds between runs": "Watchers\u00a0: secondes entre deux exécutions",
  "Web bundle directory": "Dossier du bundle web",
  "Web origins": "Origines web",
  "What a dispatch recalls and `overlord memory` reads and writes. Local (the default) indexes this workspace's tickets, notes and pins in overlord's database; Hindsight uses the `hindsight` MCP server's bank; Off turns memory off, and the sessions memory tools refuse.":
    "Ce qu'un dispatch rappelle et ce que `overlord memory` lit et écrit. Local (par défaut) indexe les {t_ticket_many}, les notes et les {t_pin_many} de cet {t_workspace} dans la base de données d'overlord\u202f; Hindsight utilise la banque du serveur MCP `hindsight`\u202f; Désactivé coupe la mémoire, et les outils de mémoire des {t_session_many} refusent.",
  "What a session of each role may use (MCP servers, skills, browser), the model it starts on, and what it is told.":
    "Ce qu'une {t_session} de chaque rôle peut utiliser (serveurs MCP, skills, navigateur), le modèle sur lequel elle démarre, et ce qu'on lui dit.",
  "What runs by itself, how Overlord upgrades, where backups and telemetry go.":
    "Ce qui tourne tout seul, comment Overlord se met à niveau, où vont les sauvegardes et la télémétrie.",
  "What the next reset gives back": "Ce que la prochaine réinitialisation rend",
  "What the panel shows, how long notes live, the dashboard.":
    "Ce que montre le panel, combien de temps vivent les notes, le tableau de bord.",
  "What the prompts call you. Empty: the main session asks you for it in conversation. One name holds in every workspace.":
    "Comment les prompts vous appellent. Vide\u00a0: la {t_main_session} vous le demande en conversation. Un seul nom vaut pour tous les {t_workspace_many}.",
  "When Overlord decides a ticket or session is stuck, and when it nudges or tells the main session.":
    "Quand Overlord juge qu'une {t_ticket} ou une {t_session} est bloquée, et quand il relance ou informe la {t_main_session}.",
  "When a session's turn fails on the provider's side (refusal, overload, no credit, error, stall, unreachable), it moves to this model for the rest of its ticket and the main session is told. Set to off, it never falls back.":
    "Quand le tour d'une {t_session} échoue côté fournisseur (refus, surcharge, plus de crédit, erreur, arrêt, injoignable), elle passe à ce modèle pour le reste de sa {t_ticket} et la {t_main_session} en est informée. Désactivé, il n'y a jamais de repli.",
  "Where a step ticked in the Chantiers card goes: its line is moved here, as `- [x]`, under the same `## Title` (added when missing), newest first. Created when it does not exist. Absolute, or ~/… for your home directory.":
    "Où va une étape cochée dans la carte Chantiers\u00a0: sa ligne est déplacée ici, en `- [x]`, sous le même `## Title` (ajouté s'il manque), les plus récentes en premier. Créé s'il n'existe pas. Chemin absolu, ou ~/… pour votre dossier personnel.",
  "Where machines enrolled as nodes of this Overlord reach the same Mimic, when it is not the Mimic address: a server's Mimic this Overlord reaches on its own host, which nodes reach by its tailnet name. Empty: the Mimic address. Each node gets its own key there when it enrolls.":
    "Où les machines inscrites comme nœuds de cet Overlord joignent le même Mimic, quand ce n'est pas l'adresse de Mimic\u00a0: le Mimic d'un serveur que cet Overlord joint sur son propre hôte, et que les nœuds joignent par son nom tailnet. Vide\u00a0: l'adresse de Mimic. Chaque nœud y reçoit sa propre clé lors de son inscription.",
  "Where écluse's API answers; its token is the state dir's `ecluse-token`.":
    "Où répond l'API d'écluse\u202f; son jeton est le `ecluse-token` du dossier d'état.",
  "Whether overlord's land may merge a called pull request that GitHub's base branch policy blocks (a required code-owner review). On: never; the slot waits until the policy is met. Ask every time: only after the user says yes to that pull request, which its merge spends. Ask once until revoked: one yes covers the repository until it lapses (the window below) or is revoked. Ask once: the same, never lapsing. Off: always, and its ticket records that the review was skipped. No session ever merges itself: `gh pr merge` is refused to all.":
    "Si le land d'overlord peut fusionner une pull request appelée que la politique de la branche de base de GitHub bloque (une relecture obligatoire des code owners). Activé\u00a0: jamais\u202f; le slot attend que la politique soit satisfaite. Demander à chaque fois\u00a0: seulement après que l'utilisateur a dit oui à cette pull request, oui que sa fusion consomme. Demander une fois, jusqu'à révocation\u00a0: un oui couvre le dépôt jusqu'à son expiration (la fenêtre ci-dessous) ou sa révocation. Demander une fois\u00a0: pareil, sans expiration. Désactivé\u00a0: toujours, et sa {t_ticket} enregistre que la relecture a été sautée. Aucune {t_session} ne fusionne jamais elle-même\u00a0: `gh pr merge` est refusé à toutes.",
  "Whether the orchestrator calls a ready merge slot: yes, for any repository and base; no, never (each slot waits for you); ask, only after you approved that slot. Applies from the next call.":
    "Si l'{t_orchestrator} appelle un slot de fusion prêt\u00a0: oui, pour tout dépôt et toute base\u202f; non, jamais (chaque slot vous attend)\u202f; demander, seulement après que vous avez approuvé ce slot. S'applique dès le prochain appel.",
  "Which kind of Google OAuth client the client id and secret belong to: web (the default) or desktop. Set OVERLORD_GOOGLE_CLIENT_TYPE in overlordd.json (or overlordd's environment) and restart overlordd; the page cannot change it.":
    "Le type de client Google OAuth auquel appartiennent l'identifiant et le secret client\u00a0: web (par défaut) ou desktop. Définissez OVERLORD_GOOGLE_CLIENT_TYPE dans overlordd.json (ou l'environnement d'overlordd) et redémarrez overlordd\u202f; la page ne peut pas le changer.",
  "Which model answers each kind of call, where Mimic lives, and what happens when a provider refuses.":
    "Quel modèle répond à chaque type d'appel, où se trouve Mimic, et ce qui se passe quand un fournisseur refuse.",
  "Who may merge and push, under what condition, as which GitHub account, and what CI counts.":
    "Qui peut fusionner et pousser, à quelle condition, avec quel compte GitHub, et ce que compte la CI.",
  "Who may sign in, how secrets are sealed and changed, and what a node may run unasked.":
    "Qui peut se connecter, comment les secrets sont scellés et changés, et ce qu'un nœud peut exécuter sans demander.",
  "With OpenTelemetry export on, overlord's log lines are sent too, as they are. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "Avec l'export OpenTelemetry activé, les lignes de journal d'overlord sont aussi envoyées, telles quelles. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "Workspace memory": "Mémoire de l'{t_workspace}",
  "Workspace name": "Nom de l'{t_workspace}",
  Yes: "Oui",
  "Your GitHub login": "Votre identifiant GitHub",
  "Your collector's base URL. Empty: http://localhost:4318 over HTTP, http://localhost:4317 over gRPC. Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.":
    "L'URL de base de votre collecteur. Vide\u00a0: http://localhost:4318 en HTTP, http://localhost:4317 en gRPC. Lu au démarrage d'overlordd\u00a0: un changement ne vaut qu'après le redémarrage d'overlordd, qui met fin à toutes les {t_session_many}.",
  "Your name": "Votre nom",
  "Your own GitHub login on this host (octocat): the only account overlord merges a pull request as past its base branch policy when Admin merges allows it, and it must be signed in to `gh` here. Never another person's account, never overlord's GitHub App. Empty: such a merge is refused. One login holds in every workspace.":
    "Votre propre identifiant GitHub sur cet hôte (octocat)\u00a0: le seul compte sous lequel overlord fusionne une pull request au-delà de la politique de sa branche de base quand Admin merges l'autorise, et il doit être connecté à `gh` ici. Jamais le compte d'une autre personne, jamais la GitHub App d'overlord. Vide\u00a0: une telle fusion est refusée. Un seul identifiant vaut pour tous les {t_workspace_many}.",
  "`git push` to a protected branch (main, master, the default)":
    "`git push` vers une branche protégée (main, master, la branche par défaut)",
  "one, or one|many; empty goes back to the default":
    "un, ou un|plusieurs\u202f; vide revient à la valeur par défaut",
  "écluse's address": "Adresse d'écluse",
  Automation: "Automatisation",
  Host: "Hôte",
  Integrations: "Intégrations",
  Merge: "Fusion",
  Models: "Modèles",
  Nodes: "Nœuds",
  Panel: "Panneau",
  Roles: "Rôles",
  Security: "Sécurité",
  Sessions: "Sessions",
  Supervision: "Supervision",
};
