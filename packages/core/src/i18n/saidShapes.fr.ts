/** The French of every sentence of a task's waiting fact (`saidShapes.json`, kept by `just server-texts`), keyed by its English template; term holes (`{t_session}`) are the panel's words. */
export const SAID_SHAPES_FR: Readonly<Record<string, string>> = {
  " ({note})": " ({note})",
  " +{n}": " +{n}",
  " within {minutes}m": " d'ici {minutes} min",
  ", {position} of {total} in its queue": ", {position} sur {total} dans sa file",
  "A pin tied to it waits on you.": "Une {t_pin} liée attend votre réponse.",
  "CI failing · {pr}": "CI en échec · {pr}",
  "CI red: {checks} · {slot_pr}": "CI rouge\u00a0: {checks} · {slot_pr}",
  "CI running · {pr}": "CI en cours · {pr}",
  "Changes requested · {pr}": "Modifications demandées · {pr}",
  "Checks fail on {pr}: {session} fixes them.":
    "Les vérifications échouent sur {pr}\u00a0: {session} les corrige.",
  "Checks still run on {pr}.": "Les vérifications tournent encore sur {pr}.",
  "In merge train {shown} · {pr}": "Dans le train de fusion {shown} · {pr}",
  "Its start prompt waits for {session}'s turn to end: overlord sends it once that turn is over.":
    "Son prompt de démarrage attend la fin du tour de {session}\u00a0: overlord l'envoie dès que ce tour est terminé.",
  "Landed in merge train {train} · {pr}": "Intégrée au train de fusion {train} · {pr}",
  "Merge call expired · {pr}": "Appel de fusion expiré · {pr}",
  "Merge called · {pr}": "Fusion appelée · {pr}",
  "Merge waits for you · {pr}": "La fusion vous attend · {pr}",
  "Nobody holds it yet: it waits to be handed to a session.":
    "Personne ne la tient pour l'instant\u00a0: elle attend d'être confiée à une {t_session}.",
  "Not given to a session yet": "Pas encore confiée à une {t_session}",
  "Not started · start prompt pending": "Pas démarrée · prompt de démarrage en attente",
  "Overlord can see no reason it waits: no task ahead of it, no question for you, nothing {session} said it waits for, no checks running and no merge in line. Ask {session} where it stands.":
    "Overlord ne voit aucune raison à cette attente\u00a0: aucune {t_ticket} devant elle, aucune question pour vous, rien que {session} ait dit attendre, aucune vérification en cours et aucune fusion en file. Demandez à {session} où elle en est.",
  "Queued behind {head_name} · {title}": "En file derrière {head_name} · {title}",
  "Session {session} ended": "{T_session} {session} terminée",
  "Session {session} is gone": "{T_session} {session} disparue",
  "Session {session} retired": "{T_session} {session} retirée",
  "Slot {slot} attached · {pr}": "Slot {slot} rattaché · {pr}",
  "Slot {slot} is called: overlord lands {pr}{expires}{step}.":
    "Le slot {slot} est appelé\u00a0: overlord fait atterrir {pr}{expires}{step}.",
  "Slot {slot} is ready: the orchestrator calls it in its turn (`merge_plan`).":
    "Le slot {slot} est prêt\u00a0: l'{t_orchestrator} l'appelle à son tour (`merge_plan`).",
  "Slot {slot}'s call ran out before {pr} merged: {session} marks it ready again to requeue it.":
    "L'appel du slot {slot} a expiré avant la fusion de {pr}\u00a0: {session} le remet à prêt pour le remettre en file.",
  "The review asked for changes on {pr}'s head: {session} fixes them and asks again.":
    "La relecture a demandé des modifications sur la tête de {pr}\u00a0: {session} les corrige et redemande.",
  "Under review by {who} · {pr}": "En relecture par {who} · {pr}",
  "Waiting behind a merge on {base} · {pr}": "En attente derrière une fusion sur {base} · {pr}",
  "Waiting for a reviewer · {pr}": "En attente d'un {t_reviewer} · {pr}",
  "Waiting for {first}{more}": "En attente\u00a0: {first}{more}",
  "Waiting on you": "Vous attend",
  "Waiting on your answer": "Attend votre réponse",
  "Waiting on: unknown": "Attente\u00a0: inconnue",
  "Waiting to be called · {pr}": "Attend d'être appelée · {pr}",
  "merge.auto-merge is ask: {pr} waits for your approval of its call (`overlord merge approve --slot {slot}`).":
    "merge.auto-merge est sur ask\u00a0: {pr} attend votre approbation de son appel (`overlord merge approve --slot {slot}`).",
  "merge.auto-merge is no: {pr} waits for you to set it to yes or ask.":
    "merge.auto-merge est sur no\u00a0: {pr} attend que vous le passiez à yes ou à ask.",
  "node {target} to come back": "le retour du nœud {target}",
  "the main session's answer": "la réponse de la {t_main_session}",
  "{checks} failed on {slot_pr}'s head {head}: {session} fixes it and pushes; a red head is neither reviewed nor called.":
    "{checks} en échec sur la tête {head} de {slot_pr}\u00a0: {session} corrige et pousse\u00a0; une tête rouge n'est ni relue ni appelée.",
  "{other} ({slot}) holds {repo} {base}'s call: {pr} is called once it merges.":
    "{other} ({slot}) détient l'appel de {repo} {base}\u00a0: {pr} est appelée dès qu'elle est fusionnée.",
  "{pr} is attached to slot {slot}: {session} marks it ready once its gate is green.":
    "{pr} est rattachée au slot {slot}\u00a0: {session} la marque prête dès que son contrôle local est vert.",
  "{pr} rides merge train {name}: it merges when the train does.":
    "{pr} voyage dans le train de fusion {name}\u00a0: elle fusionne en même temps que le train.",
  "{pr} rides the merge train {train} {driver} declared, which has no pull request yet: it is called on nothing of its own, and merges when the train's pull request does.":
    "{pr} voyage dans le train de fusion {train} déclaré par {driver}, qui n'a pas encore de pull request\u00a0: elle n'est appelée sur rien qui lui soit propre, et fusionne avec la pull request du train.",
  "{pr}'s commits are on {base} already, merged with train {train} as {sha}: its own pull request is redundant.":
    "Les commits de {pr} sont déjà sur {base}, fusionnés avec le train {train} sous {sha}\u00a0: sa propre pull request est redondante.",
  "{pr}'s review has waited {waited} min for a reviewer.":
    "La relecture de {pr} attend un {t_reviewer} depuis {waited} min.",
  "{pr}'s review waits for a free pool reviewer.":
    "La relecture de {pr} attend un {t_reviewer} libre du pool.",
  "{session} asked you something: answer its ask.":
    "{session} vous a posé une question\u00a0: répondez à sa demande.",
  "{session} declared a wait: overlord wakes it once every fact holds ({waits}).":
    "{session} a déclaré une attente\u00a0: overlord la réveille dès que tous les faits sont réunis ({waits}).",
  "{session} ended: it needs restarting, or handing to another session.":
    "{session} est terminée\u00a0: il faut la relancer, ou la confier à une autre {t_session}.",
  "{session} is gone: it needs restarting, or handing to another session.":
    "{session} a disparu\u00a0: il faut la relancer, ou la confier à une autre {t_session}.",
  "{session} retired: it needs restarting, or handing to another session.":
    "{session} est retirée\u00a0: il faut la relancer, ou la confier à une autre {t_session}.",
  "{session} runs {head_name} first: this one starts once it closes{place}.":
    "{session} traite d'abord {head_name}\u00a0: celle-ci démarre dès qu'il est fermé{place}.",
  "{what} to go live": "la mise en ligne de {what}",
  "{what} to merge": "la fusion de {what}",
  "{who} reviews {pr} at {head}.": "{who} relit {pr} à {head}.",
  "assigned {assigned}; pane {pane} {live}; {last}":
    "assignée le {assigned}\u00a0; volet {pane} {live}\u00a0; {last}",
  "last turn {at}": "dernier tour le {at}",
  "no turn on record": "aucun tour enregistré",
  "re-ran `{command}` after it ended unfinished ({n} earlier run)":
    "a relancé `{command}` après une fin inachevée ({n} exécution précédente)",
  "re-ran `{command}` after it ended unfinished ({n} earlier runs)":
    "a relancé `{command}` après une fin inachevée ({n} exécutions précédentes)",
  "run_process `{command}` idle and silent for {age}":
    "run_process `{command}` inactif et muet depuis {age}",
  "working {age} with nothing to show": "au travail depuis {age} sans rien à montrer",
  "{session} idle since its wait was released at {released}":
    "{session} inactive depuis la levée de son attente le {released}",
  "{session} {state} since {since}": "{session} {state} depuis le {since}",
  "{session}'s wait has been open since {since}":
    "L'attente de {session} est ouverte depuis le {since}",
};
