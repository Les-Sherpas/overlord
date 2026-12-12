# Overlord test coverage: before and after keeping unit tests only

Measured 2026-12-06 on main @ 81717b9b with cargo-llvm-cov 0.9.2 (nextest) and vitest 5.1.1 with @vitest/coverage-v8 5.1.1. In the Rust tables, "all" is the whole current suite (lib, bins and `tests/`). "unit-only" is `--lib --bins`, the in-crate `#[cfg(test)]` modules alone. One unit test, `footprint::analyse::tests::the_live_call_runs_omp`, fails in unit-only mode because it needs the fake-agent binary. Lines in `tests/` directories are not counted. The workspace total leaves out overlord-testkit, the test-only crate.

## Rust, per crate

| unit | lines | all: lines / regions / functions % | unit-only: lines / regions / functions % |
|---|--:|--:|--:|
| overlord | 84177 | 90.3 / 85.7 / 88.1 | 40.4 / 40.8 / 37.2 |
| overlord-core | 9709 | 95.9 / 94.7 / 95.9 | 70.7 / 70.9 / 72.4 |
| overlord-testkit | 3658 | 45.9 / 40.3 / 46.8 | 29.1 / 26.3 / 25.8 |
| overlord-db | 2036 | 93.5 / 84.7 / 93.4 | 64.4 / 56.9 / 63.8 |
| overlord-app | 36 | 66.7 / 57.1 / 71.4 | 66.7 / 57.1 / 71.4 |
| **workspace (no testkit)** | 95958 | 90.9 / 86.6 / 89.1 | 44.0 / 44.2 / 41.5 |

## Rust, overlord crate per module

| unit | lines | all: lines / regions / functions % | unit-only: lines / regions / functions % |
|---|--:|--:|--:|
| overlord/swarm | 10554 | 92.1 / 86.3 / 91.0 | 31.6 / 31.1 / 28.6 |
| overlord-core | 9709 | 95.9 / 94.7 / 95.9 | 70.7 / 70.9 / 72.4 |
| overlord/api | 8897 | 93.5 / 89.4 / 93.8 | 17.0 / 19.1 / 16.8 |
| overlord/cli | 6752 | 82.6 / 75.3 / 74.6 | 30.8 / 28.5 / 18.4 |
| overlord/merge | 5107 | 93.6 / 90.0 / 94.7 | 73.4 / 71.0 / 72.4 |
| overlord/todo | 4750 | 91.5 / 84.7 / 88.2 | 0.0 / 0.0 / 0.0 |
| overlord/upgrade | 3866 | 89.3 / 86.0 / 87.7 | 74.2 / 72.3 / 72.1 |
| overlord/rpc | 3741 | 87.9 / 86.9 / 87.0 | 41.0 / 45.0 / 39.0 |
| overlord-testkit | 3658 | 45.9 / 40.3 / 46.8 | 29.1 / 26.3 / 25.8 |
| overlord/scout | 3628 | 88.9 / 81.6 / 87.4 | 0.3 / 0.2 / 0.4 |
| overlord/processes | 3063 | 88.1 / 89.2 / 85.3 | 86.9 / 88.1 / 83.3 |
| overlord/vigie | 2668 | 89.9 / 84.2 / 84.5 | 14.6 / 13.5 / 12.1 |
| overlord/lavish | 2344 | 94.5 / 91.2 / 91.9 | 49.0 / 52.1 / 43.3 |
| overlord/store | 2257 | 94.9 / 85.1 / 97.3 | 43.2 / 40.7 / 45.9 |
| overlord-db | 2036 | 93.5 / 84.7 / 93.4 | 64.4 / 56.9 / 63.8 |
| overlord/watcher | 1918 | 92.4 / 89.8 / 89.6 | 75.2 / 76.9 / 72.1 |
| overlord/footprint | 1849 | 96.4 / 95.1 / 94.1 | 94.2 / 93.6 / 91.9 |
| overlord/config | 1656 | 94.2 / 91.1 / 93.3 | 63.0 / 59.5 / 66.3 |
| overlord/session_files | 1523 | 96.9 / 94.8 / 95.3 | 96.8 / 94.7 / 94.8 |
| overlord/guard | 1503 | 81.7 / 81.3 / 72.2 | 39.9 / 45.0 / 34.8 |
| overlord/reviewer | 1002 | 92.8 / 87.8 / 94.2 | 68.7 / 66.5 / 61.5 |
| overlord/daemon | 990 | 65.3 / 59.9 / 67.8 | 16.7 / 17.0 / 16.8 |
| overlord/channels | 961 | 91.7 / 89.1 / 94.3 | 51.0 / 51.5 / 45.0 |
| overlord/experiment | 937 | 89.4 / 88.4 / 94.6 | 51.0 / 54.0 / 48.6 |
| overlord/watch429 | 851 | 89.4 / 82.0 / 92.9 | 0.7 / 0.7 / 0.9 |
| overlord/telemetry | 824 | 91.7 / 83.7 / 90.6 | 18.9 / 16.9 / 18.7 |
| overlord/supervisor | 814 | 91.9 / 85.3 / 91.4 | 0.0 / 0.0 / 0.0 |
| overlord/doctor | 810 | 69.4 / 65.3 / 64.7 | 47.4 / 45.0 / 33.6 |
| overlord/cron | 784 | 96.0 / 87.9 / 96.4 | 24.0 / 18.6 / 20.9 |
| overlord/mcp_auth | 763 | 89.3 / 86.2 / 78.0 | 67.1 / 71.0 / 60.2 |
| overlord/ci_main | 761 | 85.5 / 85.4 / 89.5 | 54.3 / 55.1 / 53.3 |
| overlord/backup | 738 | 85.5 / 73.8 / 66.7 | 13.7 / 13.5 / 9.8 |
| overlord/secrets | 648 | 95.8 / 90.3 / 94.7 | 73.9 / 69.2 / 66.0 |
| overlord/omp | 619 | 85.3 / 82.4 / 73.7 | 84.7 / 81.7 / 72.4 |
| overlord/pins | 617 | 96.6 / 86.1 / 95.8 | 30.5 / 26.0 / 34.7 |
| overlord/mimic | 595 | 89.9 / 85.9 / 84.9 | 7.6 / 5.7 / 5.4 |
| overlord/mesh | 546 | 89.7 / 92.2 / 87.5 | 88.1 / 91.0 / 85.0 |
| overlord/jobs | 492 | 94.3 / 85.2 / 98.2 | 5.5 / 4.3 / 7.3 |
| overlord/client | 375 | 71.2 / 67.6 / 61.9 | 62.1 / 61.1 / 52.4 |
| overlord/orchestrator | 331 | 83.4 / 81.5 / 77.5 | 83.4 / 81.5 / 77.5 |
| overlord/notify | 330 | 96.1 / 90.3 / 94.6 | 0.0 / 0.0 / 0.0 |
| overlord/hindsight | 306 | 96.7 / 95.7 / 100.0 | 4.2 / 4.8 / 5.8 |
| overlord/session_host | 278 | 88.1 / 86.0 / 79.6 | 81.3 / 78.3 / 68.5 |
| overlord/titles | 275 | 96.7 / 93.7 / 97.2 | 49.8 / 50.4 / 47.2 |
| overlord/prompts | 259 | 97.3 / 93.1 / 95.3 | 19.3 / 19.6 / 27.9 |
| overlord/model | 254 | 96.5 / 94.6 / 88.6 | 53.1 / 59.3 / 68.6 |
| overlord/catalog | 253 | 89.7 / 89.1 / 93.0 | 80.2 / 75.4 / 79.1 |
| overlord/vocab | 240 | 98.3 / 97.4 / 95.2 | 97.9 / 97.2 / 95.2 |
| overlord/usage | 237 | 93.7 / 88.3 / 92.7 | 0.0 / 0.0 / 0.0 |
| overlord/tool_pins | 226 | 98.2 / 98.5 / 97.5 | 95.1 / 95.8 / 92.5 |
| overlord/mcp | 225 | 91.1 / 86.7 / 81.8 | 1.3 / 1.2 / 3.0 |
| overlord/models_file | 149 | 84.6 / 80.1 / 89.7 | 67.1 / 60.8 / 72.4 |
| overlord/session_mcp | 130 | 90.0 / 84.3 / 84.6 | 56.2 / 59.0 / 57.7 |
| overlord/caller | 122 | 99.2 / 94.5 / 100.0 | 0.0 / 0.0 / 0.0 |
| overlord/notice | 109 | 100.0 / 100.0 / 100.0 | 84.4 / 83.8 / 78.9 |
| overlord/pins_pass | 67 | 68.7 / 64.7 / 70.0 | 0.0 / 0.0 / 0.0 |
| overlord/profile | 63 | 87.3 / 86.7 / 100.0 | 81.0 / 81.9 / 92.9 |
| overlord/bind | 38 | 100.0 / 100.0 / 100.0 | 28.9 / 45.0 / 66.7 |
| overlord-app | 36 | 66.7 / 57.1 / 71.4 | 66.7 / 57.1 / 71.4 |
| overlord/digest | 32 | 96.9 / 94.3 / 87.5 | 96.9 / 94.3 / 87.5 |
| overlord/resolve | 25 | 96.0 / 95.7 / 100.0 | 0.0 / 0.0 / 0.0 |
| overlord/main | 10 | 0.0 / 0.0 / 0.0 | 0.0 / 0.0 / 0.0 |
| overlord/shell | 8 | 100.0 / 100.0 / 100.0 | 100.0 / 100.0 / 100.0 |
| overlord/sha | 7 | 100.0 / 100.0 / 100.0 | 100.0 / 100.0 / 100.0 |
| **workspace (no testkit)** | 95958 | 90.9 / 86.6 / 89.1 | 44.0 / 44.2 / 41.5 |

## Web, lines per directory (vitest v8)

"unit" is the `unit` project. "unit+storybook" adds the two Storybook browser projects; that column also counts the stories' own lines. The Playwright e2e suite has no source-coverage instrumentation, so its contribution cannot be measured.

| dir | lines | unit % | unit+storybook % |
|---|--:|--:|--:|
| src/api | 136 | 83.8 | 83.8 |
| src/client | 1719 | 58.3 | 58.6 |
| src/components | 1345 | 84.2 | 92.4 |
| src/env.ts | 2 | 100.0 | 100.0 |
| src/features/artifacts | 602 | 96.0 | 96.2 |
| src/features/asks | 798 | 94.4 | 94.5 |
| src/features/auth | 129 | 96.1 | 96.5 |
| src/features/brief | 376 | 90.4 | 96.3 |
| src/features/cats | 75 | 98.7 | 98.7 |
| src/features/chat | 3361 | 87.8 | 96.5 |
| src/features/dock | 376 | 94.9 | 94.4 |
| src/features/files | 401 | 83.5 | 89.6 |
| src/features/home | 129 | 99.2 | 99.2 |
| src/features/inbox | 1129 | 95.6 | 96.6 |
| src/features/processes | 159 | 89.3 | 90.1 |
| src/features/reading | 136 | 89.7 | 96.3 |
| src/features/roles | 99 | 97.0 | 97.0 |
| src/features/schedules | 67 | 98.5 | 98.5 |
| src/features/sessions | 510 | 93.5 | 94.3 |
| src/features/settings | 1476 | 93.3 | 97.8 |
| src/features/setup | 350 | 94.3 | 96.0 |
| src/features/shell | 484 | 95.2 | 96.7 |
| src/features/table | 627 | 93.1 | 93.9 |
| src/features/upgrade | 81 | 92.6 | 92.6 |
| src/features/usage | 196 | 100.0 | 100.0 |
| src/features/workspace | 171 | 95.9 | 96.5 |
| src/fixtures | 20 | 100.0 | 100.0 |
| src/lib | 353 | 95.5 | 96.6 |
| src/pwa.ts | 55 | 58.2 | 58.2 |
| src/routeTree.gen.ts | 32 | 100.0 | 100.0 |
| src/routes | 414 | 84.8 | 82.1 |
| src/schemas | 25 | 100.0 | 100.0 |
| src/sw | 30 | 100.0 | 100.0 |
| src/test | 167 | 93.4 | 93.4 |
| **web/src** | 16030 | 87.6 | 91.1 |
| **web/src without generated src/client** | 14311 | 91.1 | 95.0 |

## After: unit tests only

Measured on feat/unit-tests-only with the gate's counting.

- **Rust:** product code only. The test-only crate overlord-testkit and the two main.rs files are left out. Test code is left out as well: `src/tests/` by cargo-llvm-cov, and inline `#[cfg(test)] mod tests` functions by `scripts/coverage-table.ts`. The before tables above counted those inline test modules, so the before numbers are a little higher than product-only figures would be.
- **Web:** src/client, routeTree.gen.ts, main.tsx, stories, .d.ts files and src/test are left out.

`just coverage` prints these tables.

```text
crate           lines            functions
overlord         93.4%   4303 missed   90.5%
overlord-core    95.3%    310 missed   74.7%
overlord-db      96.6%     65 missed   87.1%
--------------------------------------------
rust workspace   93.7%   4678 missed   87.7%

overlord module         lines            functions
overlord/swarm           92.9%    598 missed   92.3%
overlord/api             94.6%    430 missed   91.5%
overlord/cli             91.3%    522 missed   86.7%
overlord/todo            93.4%    300 missed   88.8%
overlord/scout           92.9%    244 missed   91.7%
overlord/merge           92.0%    262 missed   93.3%
overlord/rpc             92.7%    215 missed   93.6%
overlord/vigie           97.5%     59 missed   91.0%
overlord/upgrade         95.8%     90 missed   96.3%
overlord/store           95.8%     85 missed   97.2%
overlord/lavish          93.5%    106 missed   90.1%
overlord/config          94.4%     91 missed   93.4%
overlord/processes       90.3%    133 missed   91.4%
overlord/guard           94.9%     58 missed   97.7%
overlord/watcher         93.9%     58 missed   90.6%
overlord/watch429        93.6%     53 missed   96.5%
overlord/channels        91.7%     65 missed   94.0%
overlord/supervisor      92.4%     59 missed   91.4%
overlord/cron            96.7%     25 missed   96.4%
overlord/footprint       93.3%     50 missed   88.3%
overlord/experiment      96.6%     24 missed  100.0%
overlord/session_files   95.7%     30 missed   92.8%
overlord/daemon          85.7%     99 missed   66.1%
overlord/telemetry       91.8%     56 missed   81.0%
overlord/reviewer        93.8%     41 missed   96.6%
overlord/backup          90.4%     61 missed   67.1%
overlord/doctor          93.5%     40 missed   78.2%
overlord/pins            96.6%     20 missed   94.7%
overlord/mimic           90.7%     52 missed   84.9%
overlord/secrets         95.5%     23 missed   94.2%
overlord/ci_main         94.2%     29 missed   95.3%
overlord/mcp_auth        93.8%     29 missed   83.2%
overlord/jobs            95.0%     23 missed   92.8%
overlord/notify          96.2%     12 missed   94.6%
overlord/hindsight       96.5%     10 missed  100.0%
overlord/omp             95.4%     13 missed   78.6%
overlord/mesh            93.6%     18 missed   87.3%
overlord/prompts         97.1%      7 missed   95.3%
overlord/catalog         94.5%     13 missed   93.5%
overlord/client          87.4%     29 missed   72.4%
overlord/usage           94.1%     13 missed   93.6%
overlord/mcp             92.5%     16 missed   81.8%
overlord/titles          95.7%      9 missed   96.9%
overlord/model           77.3%     47 missed   72.0%
overlord/session_host    90.1%     16 missed   84.4%
overlord/vocab           97.3%      4 missed   94.1%
overlord/tool_pins      100.0%      0 missed  100.0%
overlord/models_file     84.8%     21 missed   89.7%
overlord/caller          99.1%      1 missed  100.0%
overlord/orchestrator    91.4%      9 missed  100.0%
overlord/session_mcp     88.3%     11 missed   80.0%
overlord/pins_pass       69.8%     19 missed   70.0%
overlord/notice         100.0%      0 missed  100.0%
overlord/profile         90.9%      4 missed  100.0%
overlord/bind           100.0%      0 missed  100.0%
overlord/resolve         95.2%      1 missed  100.0%
overlord/digest         100.0%      0 missed   80.0%
overlord/sha            100.0%      0 missed  100.0%
overlord/shell          100.0%      0 missed  100.0%
----------------------------------------------------
overlord crate           93.4%   4303 missed   90.5%

rust line coverage 93.7% (69280/73958), floor 92%: ok
```

```text
web/src directory       lines
src/features/chat        96.6%    115 missed
src/features/settings    97.8%     33 missed
src/components           86.8%    178 missed
src/features/inbox       95.6%     50 missed
src/features/asks        94.4%     45 missed
src/features/table       93.1%     43 missed
src/features/artifacts   96.0%     24 missed
src/features/sessions    93.5%     33 missed
src/features/shell       97.7%     11 missed
src/routes               84.5%     64 missed
src/features/files       96.5%     14 missed
src/features/brief       90.4%     36 missed
src/features/dock        94.9%     19 missed
src/lib                  95.5%     16 missed
src/features/setup       94.3%     20 missed
src/features/usage      100.0%      0 missed
src/features/workspace   95.9%      7 missed
src/features/processes   97.5%      4 missed
src/api                  83.8%     22 missed
src/features/reading     89.7%     14 missed
src/features/auth        96.1%      5 missed
src/features/home        99.2%      1 missed
src/features/roles       96.0%      4 missed
src/features/upgrade     92.6%      6 missed
src/features/cats        98.7%      1 missed
src/features/schedules   98.5%      1 missed
src/pwa.ts               98.2%      1 missed
src/sw                  100.0%      0 missed
src/schemas             100.0%      0 missed
src/fixtures            100.0%      0 missed
src/env.ts              100.0%      0 missed
----------------------------------------------------
web/src                  94.6%    767 missed

web line coverage 94.6% (13329/14096), floor 92%: ok
```
