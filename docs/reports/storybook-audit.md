# Storybook audit and atomic reorganisation

Scope: `web/` Storybook (stories glob `src/**/*.stories.tsx`). Baseline `79305a5a6`; result on this branch.

## Before / after

| | before | after |
|---|---|---|
| Component modules (non-test, non-story `.tsx` in `web/src`) | 318 | 355 (grab-bag modules split one component per file; 11 components removed or merged away) |
| Story files / sidebar titles | 113 / 113 | 287 / 287 |
| Stories | 717 | 1398 |
| Sidebar roots | `UI`, `Components`, `Features/*`, `Settings`, `Notify` and 40 titles that were data (`Dentist`, `Website`, ...) | `Atoms` 120 stories, `Molecules` 502, `Organisms` 547, `Templates` 13, `Pages` 216 |
| Shared components with a story | 35 of 49 | every one (enforced by `components/storybookStructure.test.ts`) |

Sidebars: `sidebar-before.png`, `sidebar-after.png` (full), `sidebar-after-top.png` (dark theme) in `docs/reports/storybook-audit/`.

## Layout and rules

- Shared components: `web/src/components/{atoms,molecules,organisms,templates}/<PascalName>.tsx` with `<PascalName>.stories.tsx` beside it; non-component code moved to `web/src/lib/` (`phoneSheet`, `nativeSelect`, `useIsMobile`, `tapTarget`, `frameKit`, `useScheme`, `strip`, `panelActions`, `highlight/*`, `cite/*`, `rowFocus`).
- Feature components stay in `web/src/features/<feature>/`; their stories are `<Tier>/<Feature>/<Component>`.
- `storybookStructure.test.ts` fails when a shared component has no story, a meta title is missing, or the title is not `<Tier>/[<Feature>/]<File base name>`.
- Tier = what a component composes of our own code: atom none; molecule atoms; organism a distinct UI section; template a slot skeleton; page a route screen.

## Moved tier (examples)

- `ui/alert-dialog`, `dialog`, `sheet`, `input-group` (each renders `Button`/`Input`) atom to molecule; `ui/combobox`, `ui/sidebar` to organism.
- `ErrorBoundary`, `RouteError`, `ImageThumb` molecule to organism (compose a molecule); `SourceMark` split: `SourceGlyph` atom + `SourceMark` molecule.
- `page/Gate`, `panel/PanelPage` to templates; `PageHeader`, `PromptDialog` to organisms; `Callout`, `Section` to molecules.
- Plugin-kit atoms that landed during the audit (`Legend`, `SplitBar`, `StatLine`, `ListRow`) got stories; `ListRow` moved from molecules to atoms (it renders none of our components, its lead is a slot).
- Generic pieces lifted out of features: `StatusBadge`, `EmptyState` (was `table/TableEmpty`), `NeedsBand`, `QuestionRowShell`, `Age`, `When`, `Fact`, `Field`, `StateTag`, `ModelPicker`, `StripCell`, `LevelBars`, `MeterBar`, `CiteActions`, `DockRow`, `SessionLink`; `WorkspacePage` moved down to `features/workspace` (it imported a feature).
- Stories that rebuilt the shell by hand (`Frame`, `Home`, `SessionPage`, `HeaderControls`) deleted; `Templates/Shell/ShellLayout` is the one layout `Shell` and the stories both render.

## Merged (callers migrated, no aliases)

| Survivor | Replaced |
|---|---|
| `atoms/StatusDot` | MCP/Vault/CI/activity/rail/footer/tab-bar/target-line/history dots, StatusBadge ping dot |
| `atoms/Kbd variant="hint"` | `HintKey` |
| `atoms/InlineCode` | `TableEmpty.Code`, `Ticks`, FileLink and Markdown inline-code classes |
| `atoms/SectionHeading` | 9 uppercase-heading strings (Section, SectionPane, SchedulePanel, Centre, menus, SlotBoard, `PART_HEADING`) |
| `atoms/Spinner`, `atoms/ErrorLine` (`as`, `id`) | 6 raw spinning icons; 5 hand-written `role=alert` lines |
| `atoms/Age`, `LevelBars`, `StripCell`, `MeterBar`, `Fact` | 3 age renderers, 2 level icons, 2 footer cells, 2 hand-drawn meters, 2 definition cells |
| `molecules/CopyButton` | 5 copy buttons |
| `molecules/Banner` | `NotAnswering` / `MainOffline` markup |
| `molecules/StatStrip` on the kit's `atoms/Legend` | `Pulse` frame, `InboxGlance`, the former `StatSegment` (same swatch, count and label as `Legend`) |
| `molecules/StateTag` | 5 state-tag components |
| `molecules/Field` | 4 form-field wrappers |
| `molecules/CiteActions` | `CiteSelection` + `ArtifactCite` |
| `molecules/ErrorFallback` | `ErrorBoundary` copy of the retry block |
| `organisms/ConfirmDialog` | 10 hand-built confirm dialogs |
| `organisms/FeatureOff` | `TodosOff`, `MemoryUnavailable`, notes off-state |
| `organisms/ModelPicker` | setup, role and schedule model pickers (`settings/controls/ModelControl` kept: free `:level` entry) |
| `organisms/HeaderMenuButton`, `molecules/HeaderIconButton` | Blockers/Questions popover skeletons; header icon buttons |
| `ModelChip` (renamed) | chat `ModelPicker`, to end the name clash |

Renames that ended name clashes: `AskPointerRow` / `AskAnswerRow`, `ScheduleStateTag`, `ServerStatus`.

## Header icon buttons (Loup's report)

Cause: `COMPACT_ICON` stripped the border and fill from the Tasks toolbar's Filter, View and Search buttons when folded. Fix in `features/table/compact.ts`; Blockers, Questions, bell, dock toggle, terminal, screen/hide-panel buttons now use `HeaderIconButton` (bordered box, `size-header-control`, count and tone). Screenshots `before-header-tasks-*` / `after-header-tasks-*` (desktop, compact, phone; light, dark). Left as deliberate borderless controls: dialog/sheet close, ImageViewer, BrandZone, settings back button, PageHeader back chevron. The folded toolbar buttons keep `Button` + `COMPACT_ICON` because they show a label at wide widths.

## Removed

- `ApprovalShell`, `NodeApprovalCard`, `UserApprovalCard` + stories/tests: no live caller (the hooks stay, `QuestionsList` uses them).
- `Progress` root (callers import `ProgressTrack`/`ProgressIndicator`; file is now `ProgressTrack`), `PopoverHeader`, `AlertDialogMedia`, Dialog/AlertDialog `Overlay`/`Portal` exports, `ComboboxSeparator`/`ComboboxTrigger` exports, Sidebar `GroupAction|Input|MenuAction|MenuBadge|MenuSkeleton|Separator|Trigger`, `NewConversationDialog` (a bare `ConfirmDialog`), `isNoteQueued`, `PluginSettingsPane` export, stories of wrappers (`DataTable`, `StateTag` in sessions, `HeaderControls`).

## Tokens (source `packages/core/src/tokens`, `tokens.css` regenerated)

`rounded-xs`, `tracking-caps|caps-tight|title|title-tight`, `ring-3`, `bg-scrim` (one modal backdrop; `Sheet` was `bg-black/10`, now darker like the others), `secondary-hover|muted-hover|primary-tint(-hover)` (Bubble no longer carries oklch/color-mix literals), `shadow-active-bar(-top)`, `shadow-bar-danger|warn|info`, `shadow-chip-halo`, `shadow-sidebar-edge(-hover)`, `spacing-gate-top(-sm)`, `container-dialog|composer-tight|composer-narrow`, `max-w-measure|measure-note|measure-hint`, `size-history-glyph`. Hand-edited tokens that had no source entry were ported to the source.

## Playbook findings

Fixed: decorative spinners no longer announce "Loading"; status dots keep shape as well as colour; `ErrorLine` id for `aria-describedby`; `BrowserLiveView` `#888` fallback; blank dark `TabBar` story; Sheet backdrop contrast with the other overlays. Left: Markdown and `CopyText` copy targets are 28px with a mouse (44px on touch); count-pill contrast not re-measured; some one-off arbitrary layout values remain (`calc(12.5px...)` text sizes, `min()` dialog sizes, `flex-[1_1_16rem]`, Markdown's em rhythm).

## Not done / open

- Filter menus in inbox and table, `ScheduleBuilder` vs schedules form, `Pager` location: left, different data shapes.
- Biome size/complexity rules still fire as infos on `ImageViewer`, `Markdown`, `Sidebar`, `FilePanel` (not new).
- `biome.jsonc` override for vendored primitives now lists the files by path.
- Story ids in `scripts/{chat-room,composer-type,artifact-scroll}.ts` updated to the new sidebar ids (`pages-chat-sessionchat--home-*`, `organisms-artifacts-artifactpanel--long-*`). Their Chromium run was not possible on this host (missing `libglib`); the ids were verified against `index.json` and the Home story geometry was checked in WebKit (log 358x507 above the box on a 390 phone; 768x571 at 1440). CI runs the real scripts.
