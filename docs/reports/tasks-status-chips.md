# Tasks table: status chips

The Status column draws one chip from a fixed set. overlordd's facts derive it (`packages/core/src/sessions/taskStatus.ts`): the session's turn and pane, the ticket's waiting fact (`Subject.waiting`), the Blockers card holding it (`WaitingOn.card`), its ask, its merge slot and its checks. The watcher no longer writes a status. Under the chip is what ends the wait: a catalog condition with its argument (`until #306 merges`), a custom script's name with its description on hover, a parked card's own condition, or the task it waits behind, as a link.

| Chip | Status (tooltip) | Comes from |
|---|---|---|
| Working | Working | session in a turn on the ticket |
| Checks | Waiting on checks | checks running, or a `pr-checks-done` / `trunk-checks-done` / `run-done` card |
| Failing | Checks failing | a red check on the head or the PR |
| Review | Waiting on review | pool review waiting or running, or a review card |
| Changes | Changes requested | review verdict `changes` |
| Merge | Waiting on merge | slot preparing/ready/called/expired, base busy, or a `pr-merged` / `outside-pr-merged` card |
| You | Waiting on you | an open ask, or a merge that `merge.auto-merge` keeps for you |
| Guard | Blocked by guard | a `rule` card |
| Parked | Parked | a `parked` card |
| Waiting | Waiting | any other wait card (time, window, node, probe…) |
| Task | Waiting on task | a dependency or a `task` card |
| Stuck | Stuck | session down or gone, or a broken card |
| Queued | Not started | unassigned, start prompt pending, queued behind another task |
| Idle | Idle | open, nobody in a turn, nothing overlordd knows explains it |
| Done | Done | closed |

## Every chip, light and dark

One invented task per status (the Working row also carries a pending ask):

![Every chip, light](tasks-status-chips/chips-light.png)

![Every chip, dark](tasks-status-chips/chips-dark.png)

## Branch CI, main CI and queue builds

Every CI bar carries a label chip, and its running segments take the same tone: **branch CI** (info) for the pull request's head, **main CI** (accent) for the push pipeline on its merge commit, **queue build** (purple) for écluse's build of its merge-queue candidate. Passed and failed segments keep their own colours. The Tasks table and the ticket panel draw the same bar.

![CI kinds, light](tasks-status-chips/ci-kinds-light.png)

![CI kinds, dark](tasks-status-chips/ci-kinds-dark.png)
