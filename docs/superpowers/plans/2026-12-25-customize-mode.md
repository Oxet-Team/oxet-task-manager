# Customize Mode and Layouts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let people hide, move and add back tabs, columns, toolbar parts and process menu items in place, keep several named layouts, and collect less data when less is shown.

**Architecture:** One catalog in `tm-core` describes every part. A layout is an ordered list of part IDs plus widths and sorting, and all rules (hide, move, undo, reset) are plain tested functions in `tm-core`. `tm-ui` draws whatever the active layout lists and saves each layout as its own JSON file. The active layout's combined data needs are passed to the sampler thread, and `tm-win` skips what is not needed.

**Tech Stack:** Rust 1.100.1 (edition 2024), GPUI 0.3.0, `windows` 0.62.2, serde / serde_json (already used by `tm-ui`), flume.

**Spec:** [docs/superpowers/specs/2026-12-25-customize-mode-design.md](../specs/2026-12-25-customize-mode-design.md)

## Global Constraints

- Windows 10 and 11 x64. No new dependencies in any crate.
- `tm-core` stays free of Windows, GPUI and serde. Process and system calls stay in `tm-win`. Windows, controls and layout files stay in `tm-ui`.
- Private working set stays under 50 MB (baseline about 25 MB).
- No telemetry and no network use.
- Works at 840 by 580 and in Dark and Light themes. Every new color goes through `theme::rgb` and gets a light mapping in `theme.rs`.
- Parts are saved by permanent ID, never by position. Published IDs never change.
- Visible text says "RAM", never "Memory". The saved preference value `"memory"` stays.
- New UI code goes in new files, not in `crates/tm-ui/src/lib.rs`, which only gets calls and fields.
- Before every commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` all pass.
- Commit with `git commit -s`, on branch `feat/customize-mode`. Never push, and never commit `Architecture.txt` or `img/`.

## Review Focus

1. **A layout file named `full.json` is damaged.** Its contents must survive on disk while Oxet runs with a replacement. Test in Task 4.
2. **Saving fails (disk full, folder read-only).** Say so once and keep running with the changes in memory. Test in Task 4.
3. **Restoring a built-in when the user's own layout already uses its name.** The restored one becomes "Simple 2", and the user's is untouched. Test in Task 2.
4. **A program's description contains line breaks, text-direction characters or 500 characters.** Name stays one readable line and cannot reorder nearby text. Test in Task 3.
5. **A process exits while the confirmation listing it is open, and Windows reuses its PID.** The new process is not ended. The worker already checks PID plus start time, so prompts must keep passing the original `ProcessTarget`s. Test in Task 3.

## File Structure

| File | Responsibility |
|---|---|
| `crates/tm-core/src/parts.rs` (new) | Part catalog, `Area`, `BuiltIn`, `DataNeeds` |
| `crates/tm-core/src/layout.rs` (new) | `Layout`, `LayoutSet`, rules, `EditHistory` |
| `crates/tm-core/src/end_prompt.rs` (new) | Wording for end-task confirmations |
| `crates/tm-core/src/{model,tracker,group,query}.rs` | Software name, optional RAM values, what was collected, new sorts |
| `crates/tm-win/src/collector.rs`, `pdh.rs` | Software name lookup, skipping data |
| `crates/tm-ui/src/layout_store.rs` (new) | Layout files, order, migration |
| `crates/tm-ui/src/process_table.rs` (new) | Header and cells for any column list |
| `crates/tm-ui/src/process_parts.rs` (new) | Toolbar parts and process menu items |
| `crates/tm-ui/src/layout_switcher.rs` (new) | Three switcher positions and Settings > Layouts |
| `crates/tm-ui/src/customize.rs` (new) | Customize bar, + Add, dragging, keyboard, locking |
| `crates/tm-app/src/main.rs` | Passes data needs to the sampler |

---

### Task 1: Part catalog and data needs

**Files:** Create `crates/tm-core/src/parts.rs`. Modify `crates/tm-core/src/lib.rs` (export). Tests inside `parts.rs`.

**Interfaces:**
- Produces:

```rust
pub enum Area { Tabs, Columns, Toolbar, Menu }            // Copy, Eq, Hash; Area::ALL
pub enum BuiltIn { Full, Simple, Gaming }                 // Copy, Eq; BuiltIn::ALL, id() -> &'static str, name() -> &'static str
pub struct DataNeeds(u32);                                // Copy, Eq, Default (= NONE)
impl DataNeeds {
    pub const NONE; pub const SERVICES; pub const PROCESS_NETWORK; pub const GPU;
    pub const PRIVATE_RAM; pub const DETAILS; pub const COMMAND_LINE; pub const ALL;
    pub const fn union(self, other: Self) -> Self;
    pub const fn contains(self, other: Self) -> bool;
    pub const fn bits(self) -> u32; pub const fn from_bits(bits: u32) -> Self;  // unknown bits dropped
}
pub struct PartSpec { pub id: &'static str, pub area: Area, pub label: &'static str,
    pub needs: DataNeeds, pub built_ins: &'static [BuiltIn], pub since: u32 }
pub const CATALOG_REVISION: u32 = 1;
pub fn catalog() -> &'static [PartSpec];
pub fn part(area: Area, id: &str) -> Option<&'static PartSpec>;
```

Catalog values. `F`, `S`, `G` mean Full, Simple, Gaming. Catalog order is the default order, except Gaming's columns, which Task 2 fixes. Every `since` is 1.

| Area | ID / label / built-ins / needs |
|---|---|
| Tabs | `processes` Processes FSG none; `performance` Performance FSG GPU; `details` Details F DETAILS+PRIVATE_RAM+GPU+COMMAND_LINE; `services` Services F SERVICES |
| Columns | `name` Name FSG; `status` Status F; `publisher` Publisher F; `pid` PID F; `cpu` CPU FSG; `ram` RAM FSG PRIVATE_RAM; `disk` Disk F; `network` Network F PROCESS_NETWORK; `gpu` GPU FG GPU; `process_name` Process name (none); `command_line` Command line (none) COMMAND_LINE; `ram_full` RAM (full) (none) |
| Toolbar | `search` Search FSG; `run` Run new task F; `end` End task FSG; `efficiency` Efficiency mode FG; `pause` Pause F; `network_activate` Network: activate F |
| Menu | all FSG: `expand` Expand/Collapse; `end` End task; `end_tree` End process tree; `efficiency` Efficiency mode; `details` Details; `open_in_details` Open in Details; `open_location` Open file location; `copy_details` Copy details |

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn ids_are_unique_within_an_area() { /* collect (area, id) into a HashSet; len == catalog().len() */ }
#[test] fn process_name_command_line_and_full_ram_are_in_no_built_in() {
    for id in ["process_name", "command_line", "ram_full"] {
        assert!(part(Area::Columns, id).unwrap().built_ins.is_empty());
    }
}
#[test] fn needs_combine_and_round_trip() {
    let n = DataNeeds::GPU.union(DataNeeds::SERVICES);
    assert!(n.contains(DataNeeds::GPU) && !n.contains(DataNeeds::DETAILS));
    assert_eq!(DataNeeds::from_bits(n.bits()), n);
    assert_eq!(DataNeeds::from_bits(u32::MAX), DataNeeds::ALL);
}
```

- [ ] **Step 2:** Run `cargo test -p tm-core parts`. Expected: does not compile, `parts` items missing.
- [ ] **Step 3:** Implement `parts.rs` with the interface and table above, and export everything from `lib.rs`.
- [ ] **Step 4:** Run `cargo test -p tm-core parts`. Expected: 3 passed.
- [ ] **Step 5:** Create branch `feat/customize-mode`, then commit the design, mockup, this plan and the new code: `feat(core): add catalog of customizable parts`.

---

### Task 2: Layouts, rules and undo

**Files:** Create `crates/tm-core/src/layout.rs`. Modify `crates/tm-core/src/lib.rs`. Tests inside `layout.rs`.

**Interfaces:**
- Consumes: Task 1.
- Produces:

```rust
pub struct SavedSort { pub column: String, pub descending: bool }
pub struct LayoutContent {                       // Clone, PartialEq, Debug
    pub tabs: Vec<String>, pub columns: Vec<String>, pub toolbar: Vec<String>, pub menu: Vec<String>,
    pub widths: BTreeMap<String, f32>,           // only widths the user changed
    pub name_auto_grow: bool, pub sort: SavedSort }
impl LayoutContent {
    pub fn built_in(which: BuiltIn) -> Self;     // widths empty, auto-grow true, sort cpu descending
    pub fn parts(&self, area: Area) -> &[String];
    pub fn visible(&self, area: Area) -> Vec<&'static PartSpec>;   // unknown IDs skipped
    pub fn shows(&self, area: Area, id: &str) -> bool;
    pub fn needs(&self) -> DataNeeds;            // union over visible tabs and columns; columns count only if the processes tab is shown
}
pub struct Layout { pub id: String, pub name: String, pub built_in: Option<BuiltIn>,
    pub edited: bool, pub revision: u32, pub content: LayoutContent, pub original: Option<LayoutContent> }
pub enum LayoutError { LastTab, LastIdentityColumn, LastLayout, EmptyName, NameTooLong, NameTaken }  // Display gives the user-facing text
pub struct LayoutSet { /* private: ordered Vec<Layout>, active id */ }
impl LayoutSet {
    pub fn built_ins() -> Self;                                   // Full, Simple, Gaming; Full active
    pub fn from_parts(layouts: Vec<Layout>, active: &str) -> Option<Self>;   // None if empty; unknown active => first
    pub fn layouts(&self) -> &[Layout];  pub fn active(&self) -> &Layout;
    pub fn switch(&mut self, id: &str) -> bool;
    pub fn create_from_active(&mut self, reserved_ids: &[String]) -> String;  // returns new id, now active
    pub fn rename_active(&mut self, name: &str) -> Result<(), LayoutError>;
    pub fn delete_active(&mut self) -> Result<(), LayoutError>;
    pub fn move_layout(&mut self, id: &str, to_index: usize);
    pub fn hide(&mut self, area: Area, id: &str) -> Result<(), LayoutError>;
    pub fn show(&mut self, area: Area, id: &str);
    pub fn move_part(&mut self, area: Area, id: &str, to_visible_index: usize);
    pub fn set_width(&mut self, column: &str, width: f32);
    pub fn set_name_auto_grow(&mut self, on: bool);
    pub fn set_sort(&mut self, sort: SavedSort);
    pub fn reset_active(&mut self);
    pub fn restore_missing_built_ins(&mut self);
    pub fn reset_built_ins(&mut self);                            // restores missing ones and overwrites the three
    pub fn new_parts(&self) -> Vec<&'static PartSpec>;            // hidden parts with since > active.revision
    pub fn mark_parts_seen(&mut self);                            // active.revision = CATALOG_REVISION
    pub fn apply_update(&mut self, catalog: &[PartSpec], revision: u32);
}
#[derive(Default)] pub struct EditHistory { /* private Vec<LayoutSet> */ }
impl EditHistory { pub fn record(&mut self, before: &LayoutSet); pub fn undo(&mut self, set: &mut LayoutSet) -> bool;
    pub fn can_undo(&self) -> bool; pub fn clear(&mut self); }
```

Fixed values and rules:
- Gaming columns: `name, cpu, gpu, ram`. IDs are `full`, `simple`, `gaming`. User layouts take the lowest free `layout-N`, starting at 1, skipping `reserved_ids`.
- New layout names: "My layout", then "My layout 2", and so on. Names are trimmed, 1 to 30 characters, compared with `to_lowercase`.
- `original` is `Some` only for user layouts and holds the content at creation.
- `hide`, `show`, `move_part` set `edited = true`. Width, auto-grow and sort changes do not. `reset_active` on a built-in and `reset_built_ins` set it to false.
- `move_part` counts visible parts only. Unknown IDs keep their place relative to the part before them.
- `apply_update` replaces part lists of unedited built-ins with the catalog's current definition, keeping widths and sort, and sets their revision. Other layouts are untouched.
- Error text: LastTab "Keep at least one tab."; LastIdentityColumn "Keep Name, Process name or PID, so rows can be told apart."; LastLayout "Keep at least one layout."; EmptyName "Enter a name."; NameTooLong "Use 30 characters or fewer."; NameTaken "That name is already used."

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn built_ins_match_the_design() {
    let ids = |b, a| LayoutContent::built_in(b).parts(a).to_vec();
    assert_eq!(ids(BuiltIn::Full, Area::Columns), ["name","status","publisher","pid","cpu","ram","disk","network","gpu"]);
    assert_eq!(ids(BuiltIn::Simple, Area::Columns), ["name","cpu","ram"]);
    assert_eq!(ids(BuiltIn::Gaming, Area::Columns), ["name","cpu","gpu","ram"]);
    assert_eq!(ids(BuiltIn::Gaming, Area::Toolbar), ["search","end","efficiency"]);
    assert_eq!(ids(BuiltIn::Simple, Area::Tabs), ["processes","performance"]);
}
#[test] fn last_tab_and_last_identity_column_stay() {
    let mut s = LayoutSet::built_ins(); s.switch("simple");
    assert_eq!(s.hide(Area::Columns, "name"), Err(LayoutError::LastIdentityColumn));
    s.show(Area::Columns, "pid");
    assert_eq!(s.hide(Area::Columns, "name"), Ok(()));
    s.hide(Area::Tabs, "performance").unwrap();
    assert_eq!(s.hide(Area::Tabs, "processes"), Err(LayoutError::LastTab));
}
#[test] fn hiding_the_sorted_column_falls_back() {
    // Simple, sort ram: hide ram => cpu, descending. Then hide cpu => first column "name", ascending.
}
#[test] fn undo_covers_delete_across_layouts() {
    let mut s = LayoutSet::built_ins(); let mut h = EditHistory::default();
    h.record(&s); s.hide(Area::Columns, "gpu").unwrap();
    h.record(&s); s.delete_active().unwrap();
    assert_eq!(s.active().id, "simple");
    assert!(h.undo(&mut s)); assert_eq!(s.active().id, "full"); assert!(!s.active().content.shows(Area::Columns, "gpu"));
    assert!(h.undo(&mut s)); assert!(s.active().content.shows(Area::Columns, "gpu")); assert!(!h.undo(&mut s));
}
#[test] fn deleting_the_last_in_order_selects_the_previous() { /* switch gaming, delete => simple */ }
#[test] fn the_only_layout_cannot_be_deleted() { /* delete twice ok, third => LastLayout */ }
#[test] fn names_are_trimmed_unique_and_limited() {
    // "  " => EmptyName; "SIMPLE" while on full => NameTaken; 31 chars => NameTooLong; 30 "é" => Ok;
    // renaming to the same name in different case => Ok
}
#[test] fn user_layout_resets_to_how_it_was_created() { /* create from simple, hide ram, reset => ram back, name kept */ }
#[test] fn restoring_a_built_in_never_takes_a_users_name() {
    // delete simple; create a layout and rename it "Simple"; restore => ids contain "simple", its name is "Simple 2", user's name unchanged
}
#[test] fn restore_missing_leaves_edited_built_ins_alone() { /* hide gpu in full; restore; gpu still hidden */ }
#[test] fn unknown_parts_are_ignored_but_kept_when_moving() {
    // columns ["name","future","cpu","ram"]; move_part("ram", 0) => ["ram","name","future","cpu"]; visible has 3
}
#[test] fn updates_reach_only_unedited_built_ins_a_part_belongs_to() {
    // synthetic catalog = catalog() + column "temp" since 2 built_ins [Full]; edit gaming; user layout exists; full has widths and sort set
    // => full contains "temp" and keeps widths and sort; simple, gaming and user layout do not contain it
}
#[test] fn width_and_sort_changes_do_not_count_as_editing() { /* edited == false */ }
#[test] fn needs_follow_what_is_shown() {
    let c = LayoutContent::built_in(BuiltIn::Full); assert_eq!(c.needs(), DataNeeds::ALL);
    // simple without the performance tab => exactly PRIVATE_RAM
}
```

- [ ] **Step 2:** Run `cargo test -p tm-core layout`. Expected: does not compile.
- [ ] **Step 3:** Implement `layout.rs`.
- [ ] **Step 4:** Run `cargo test -p tm-core layout`. Expected: 14 passed.
- [ ] **Step 5:** Commit `feat(core): add layouts, editing rules and undo`.

---

### Task 3: Software names, optional RAM values and honest prompts

**Files:** Create `crates/tm-core/src/end_prompt.rs`. Modify `crates/tm-core/src/{model,tracker,group,query,lib}.rs`, `crates/tm-win/src/collector.rs`, `crates/tm-app/src/main.rs`, and the readers of changed fields in `crates/tm-ui/src/lib.rs`.

**Interfaces:**
- Produces:

```rust
// ProcessReading and ProcessSnapshot: add
pub description: Option<String>,            // cleaned software name
// change on both: u64 -> Option<u64>
pub working_set_bytes: Option<u64>, pub private_working_set_bytes: Option<u64>,
impl ProcessSnapshot { pub fn display_name(&self) -> &str }     // description, else name
pub fn clean_description(raw: &str) -> Option<String>;          // in model.rs
// Snapshot: add
pub collected: DataNeeds,
// RateTracker::ingest gains a last argument:  collected: DataNeeds
// ProcessSortColumn: add ProcessName, Pid, CommandLine, RamFull; rename Memory to Ram
impl ProcessSortColumn { pub fn from_part_id(id: &str) -> Option<Self>; pub fn part_id(self) -> &'static str }
pub struct EndPrompt { pub heading: String, pub items: Vec<String> }
pub fn end_task_prompt(display_name: &str, main: &ProcessTarget, targets: &[ProcessTarget], tree: bool) -> EndPrompt;
```

Rules:
- `clean_description`: turn control characters and line breaks into spaces, drop U+200E, U+200F, U+202A to U+202E and U+2066 to U+2069, collapse whitespace, trim, cut to 120 characters. Empty gives `None`.
- `working_set_bytes` is `None` when the process cannot be opened. Private RAM keeps today's fallback to the full figure only when its counter is unavailable. If neither exists it is `None`.
- Group totals are `Some` if any member is `Some`. `None` sorts below every value.
- Name sorts by `display_name()`. PID, Process name, Name and Command line start ascending. RAM (full) starts descending. Grouping and `is_windows_image` keep using `name` and the path.
- Search also matches `display_name()`.
- In the tracker, `collected` drops `PROCESS_NETWORK` for the first sample after network data starts, because a rate needs two samples.
- For now `tm-win` passes `DataNeeds::ALL`. Task 10 changes that.
- Prompt wording: single `Windows Explorer: explorer.exe (PID 5016)`. Group `Web Browser: browser.exe (PID 4412) and 5 more processes` ("1 more process" for one). Tree adds `, including everything it started`. `items` lists `name (PID n)` with the main process first, and is empty for one target. When the display name equals the process name, leave out the `Name: ` prefix.

- [ ] **Step 1: Write failing tests**

```rust
// model.rs
#[test] fn descriptions_become_one_safe_line() {
    assert_eq!(clean_description("Web\r\n Browser\t").as_deref(), Some("Web Browser"));
    assert_eq!(clean_description("a\u{202E}exe.txt").as_deref(), Some("aexe.txt"));
    assert_eq!(clean_description(&"x".repeat(500)).unwrap().chars().count(), 120);
    assert_eq!(clean_description(" \u{200F}\n"), None);
}
// query.rs
#[test] fn search_finds_software_and_process_names() { /* description "Web Browser", name "wb.exe": "web" and "wb.exe" both match */ }
#[test] fn missing_ram_sorts_below_zero() { /* None, Some(0), Some(5) descending => 5, 0, None */ }
#[test] fn sort_columns_round_trip_through_part_ids() { /* every catalog column id => from_part_id => part_id is the same id */ }
// group.rs
#[test] fn group_ram_ignores_unavailable_members() { /* Some(100), None => Some(100); None, None => None */ }
#[test] fn a_false_description_does_not_change_grouping() { /* description "Windows Explorer", is_windows_image false => Background */ }
// tracker.rs
#[test] fn network_is_not_reported_as_collected_until_a_rate_exists() { /* NONE, ALL, ALL => second lacks PROCESS_NETWORK, third has it */ }
// end_prompt.rs
#[test] fn prompts_name_the_real_process() { /* the four wordings above, exact strings; main listed first even when it is not first in targets */ }
```

- [ ] **Step 2:** Run `cargo test -p tm-core`. Expected: does not compile.
- [ ] **Step 3:** Implement the `tm-core` changes and update its existing test helpers.
- [ ] **Step 4:** In `collector.rs`, replace `publisher_for_path` with `version_info_for_path(path: &str) -> VersionInfo { publisher: Option<String>, description: Option<String> }`, reading `CompanyName` and `FileDescription` from the same block, cached in the existing two maps. Extend the existing kernel32 test to assert both fields are non-blank when present, and rename it `version_info_reads_a_system_file_when_present`.
- [ ] **Step 5:** Update `lib.rs` and `main.rs` readers so everything compiles, showing "—" for `None`. Route all end-task prompts (row, group, tree, Details tab) through `end_task_prompt`, change `ModalState::EndTask` to hold `prompt: EndPrompt` and `targets: Vec<ProcessTarget>`, and show `items` in a list that scrolls after 8 rows.
- [ ] **Step 6:** In `crates/tm-win/src/actions.rs`, move the success text into `fn ended_message(targets: &[ProcessTarget]) -> String`: `Ended explorer.exe.`, `Ended browser.exe and 1 more process.`, `Ended browser.exe and 5 more processes.` Today groups only show a count. Callers must put the main process first in `targets`, so change `tree_targets_for` to do that. Test the three texts in `ended_messages_use_the_process_name`. Add `a_reused_pid_is_not_ended`: spawn `cmd.exe /c pause` with piped stdin, call `execute` with its PID and a start time one lower than the real one, then assert the result is not `ok` and the child is still running. Kill the child at the end of the test. If the actions already behave this way, the tests simply pass.
- [ ] **Step 7:** Run `cargo test --workspace`. Expected: all pass. Run `cargo run --bin oxet-task-manager -- --dump`. Expected: a process table with sensible values.
- [ ] **Step 8:** Commit `feat: read software names and show real process names in prompts`.

---

### Task 4: Saving layouts

**Files:** Create `crates/tm-ui/src/layout_store.rs`. Modify `UiPrefs` and `SpikeApp` in `crates/tm-ui/src/lib.rs`. Tests inside `layout_store.rs`, using a unique folder under `std::env::temp_dir()` that each test removes.

**Interfaces:**
- Consumes: Task 2.
- Produces:

```rust
pub enum SwitcherPosition { Sidebar, Title, Tabs }       // default Sidebar; saved as "sidebar" | "title" | "tabs"
pub struct LegacyTable { pub widths: [f32; 8], pub name_auto_grow: bool, pub sort_column: usize, pub sort_descending: bool }
pub struct Loaded { pub set: LayoutSet, pub reserved_ids: Vec<String>, pub damaged: Vec<String> }
pub struct LayoutStore { /* dir: PathBuf, reserved: Vec<String> */ }
impl LayoutStore {
    pub fn new(dir: PathBuf) -> Self;
    pub fn default_dir() -> PathBuf;                      // %LOCALAPPDATA%\Oxet\Task Manager\layouts
    pub fn load(&mut self, order: &[String], active: &str, legacy: Option<&LegacyTable>) -> Loaded;
    pub fn save(&self, set: &LayoutSet, prune: bool) -> std::io::Result<()>;
}
```

`UiPrefs` gains `active_layout: String` (default `"full"`), `layout_order: Vec<String>` and `switcher: String`, all with serde defaults. Existing width and sort fields stay readable for migration. `SpikeApp` gains `layouts: LayoutSet`, `layout_store: LayoutStore`, `switcher: SwitcherPosition`, and `fn update_layouts(&mut self, cx, f: impl FnOnce(&mut LayoutSet))`, which applies a change and schedules a save.

Rules:
- Each file is `<id>.json`, with a `version: 1` field and mirrored serde structs in this file. An ID may contain only `a-z`, `0-9` and `-`, and must match the file name. Anything else counts as damaged.
- Write to `<id>.json.tmp`, flush, then rename over the target.
- `prune` deletes layout files not in the set, except reserved ones. Pass `true` only outside Customize mode and on exit.
- A damaged file's ID is reserved: never written, never deleted. If its layout is needed, use the next free ID (`full-2`).
- No folder or no `.json` files means a first start: use the built-ins, and copy legacy widths, auto-grow and sort into Full. Old column order is `name, status, publisher, cpu, ram, disk, network, gpu`. Copy only widths that differ from today's defaults.
- Loaded files missing from `order` go at the end, by name. Call `apply_update` after loading.
- Save with the existing 350 ms delay, and also immediately in `on_app_quit`, so a change made just before closing is kept.
- A failed save shows "Could not save your layout. Changes will be lost when Oxet closes." once, until a later save works. Damaged files show one notice naming them.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn layouts_survive_a_round_trip() { /* hide, move, width, sort, user layout with original, unknown id "future": equal after save + load */ }
#[test] fn first_start_carries_old_widths_and_sort_into_full() {
    // widths[4] = 140.0, sort_column 4 ascending => full has widths {"ram": 140.0}, sort ram ascending; simple untouched
}
#[test] fn old_settings_files_still_load() { /* a v0.1.1 ui-state.json string => UiPrefs parses, theme kept, active_layout "full" */ }
#[test] fn a_damaged_full_layout_is_never_overwritten() {
    // write "{oops" to full.json only; load => usable set, damaged ["full.json"], active id "full-2";
    // save(prune = true); full.json still reads "{oops"
}
#[test] fn one_damaged_file_does_not_hide_the_others() {}
#[test] fn a_file_whose_id_does_not_match_its_name_is_damaged() { /* simple.json containing id "../evil" */ }
#[test] fn deleted_layouts_stay_until_pruned() { /* save(false) keeps the file; save(true) removes it; the next load does not bring a deleted built-in back */ }
#[test] fn a_failed_save_reports_an_error() { /* the folder path is an existing file => Err, and the set is unchanged */ }
#[test] fn a_leftover_temp_file_is_ignored() {}
```

- [ ] **Step 2:** Run `cargo test -p tm-ui layout_store`. Expected: does not compile.
- [ ] **Step 3:** Implement the store, preferences and `SpikeApp` fields.
- [ ] **Step 4:** Run `cargo test -p tm-ui`. Expected: 9 passed.
- [ ] **Step 5:** Commit `feat(ui): save each layout in its own file`.

---

### Task 5: Processes table drawn from the layout

**Files:** Create `crates/tm-ui/src/process_table.rs`. Modify `crates/tm-ui/src/lib.rs` (remove `Column`, `COLUMN_*`, `render_header`, `text_cell`, `metric_cell`, `heat_hex`, and the hand-written cells), `crates/tm-app/src/main.rs`, `README.md`.

**Interfaces:**
- Consumes: `LayoutContent::visible(Area::Columns)`, `SavedSort`, `ProcessSortColumn::from_part_id`, `Snapshot::collected`, `update_layouts`.
- Produces:

```rust
pub struct ColumnStyle { pub min: f32, pub default: f32, pub metric: bool }
pub fn column_style(id: &str) -> ColumnStyle;
pub fn column_widths(content: &LayoutContent, available: f32) -> Vec<(&'static str, f32)>;
pub enum CellValue { Text(String), Waiting, Missing }
pub fn cell_value(id: &str, process: &ProcessSnapshot, collected: DataNeeds) -> CellValue;
pub fn heat(id: &str, process: &ProcessSnapshot, total_ram: u64) -> f32;     // 0.0..=1.0, today's formulas
pub(crate) fn render_header(..) -> AnyElement;  pub(crate) fn render_cell(..) -> AnyElement;
```

Minimum / default widths: name 100/420, status 96/124, publisher 120/170, cpu 68/76, ram 76/88, disk 76/88, network 76/88, gpu 60/66 (as today), pid 60/72, process_name 100/160, command_line 120/360, ram_full 84/96. When Name is shown and auto-grow is on, Name fills the spare width. Otherwise columns keep their widths.

`Waiting` shows "...". `Missing` shows "-" for the new columns and "—" where today's app does. Tooltips: Name shows `process name (PID n)`; Command line shows the full text, wrapped at 600 px; RAM (full) on a group shows "Approximate: shared memory can be counted more than once."

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn name_fills_spare_width_only_when_shown_and_growing() {}
#[test] fn widths_never_go_below_the_minimum() { /* saved cpu width 5.0 => 68.0; NaN => default 76.0 */ }
#[test] fn data_that_is_not_collected_is_never_a_number() {
    // private RAM None or gpu None with NONE collected => Waiting; the same with ALL collected => Missing; Some(0) with ALL => Text
}
#[test] fn every_catalog_column_has_a_value_and_style() { /* loop over catalog columns, no panic, default >= min */ }
#[test] fn group_rows_show_their_main_process() { /* aggregate of two => pid and process_name of the root */ }
```

- [ ] **Step 2:** Run `cargo test -p tm-ui process_table`. Expected: does not compile.
- [ ] **Step 3:** Implement the file. In `lib.rs`, loop over visible columns for the header and rows. Sorting and resizing go through `update_layouts`. `rebuild_rows` takes its sort from the active layout.
- [ ] **Step 4:** Replace visible "Memory" with "RAM" in `lib.rs` (Details column, Performance title, "Dedicated RAM", "Shared RAM", "Dedicated GPU RAM", "Shared GPU RAM", "RAM (private)"), in `--dump`, and where the README describes the interface. Keep `ResourceKey`'s saved value `"memory"`.
- [ ] **Step 5:** Run `cargo test --workspace`. Expected: all pass. Run the app and compare Full with v0.1.1: same rows, sorting, resizing, colors and scrolling, plus the PID column.
- [ ] **Step 6:** Commit `feat(ui): draw the Processes table from the active layout`.

---

### Task 6: Toolbar, menu and sidebar drawn from the layout

**Files:** Create `crates/tm-ui/src/process_parts.rs`. Modify `crates/tm-ui/src/lib.rs` (toolbar, process menu, `render_sidebar`, `handle_key`, `set_view`).

**Interfaces:**
- Consumes: `LayoutContent::visible`, `shows`.
- Produces:

```rust
pub enum MenuRow { Item(&'static str), Divider }
pub fn menu_rows(ids: &[&'static str], available: impl Fn(&str) -> bool) -> Vec<MenuRow>;
pub fn toolbar_ids(content: &LayoutContent, paused: bool, network_inactive: bool, searching: bool) -> Vec<&'static str>;
pub fn view_after_layout_change(current: View, content: &LayoutContent) -> View;
pub fn shortcut_view(number: u8, content: &LayoutContent) -> Option<View>;    // 1..=4 fixed to processes, performance, details, services
```

Rules:
- Menu groups for dividers: `expand` / `end, end_tree, efficiency` / `details, open_in_details, open_location, copy_details`. Put a divider wherever neighbours come from different groups.
- `expand` is available only for groups, and `open_in_details` only while the Details tab is shown.
- The Details tab keeps its own fixed menu, exactly as it is today, including no Customize item. Mark which one is open with `MenuState.source: MenuSource { Processes, Details }`.
- `toolbar_ids` adds `pause` at the end while paused, and `search` at the start while searching (query not empty or focused), if they are hidden. It includes `network_activate` only when it and the Network column are shown and `network_inactive` is true.
- Settings is always in the sidebar and never leaves on a layout change.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn dividers_never_double_or_sit_at_an_edge() { /* full order; only ["end"]; ["copy_details","end","details"]; empty */ }
#[test] fn open_in_details_needs_the_details_tab() {}
#[test] fn a_paused_app_always_offers_resume() { /* Simple, paused => contains "pause"; not paused => does not */ }
#[test] fn a_hidden_search_appears_while_searching() {}
#[test] fn network_activation_needs_the_network_column() {}
#[test] fn hidden_tabs_ignore_their_shortcut_and_are_left() {
    // Simple: shortcut 3 => None, 1 => Processes; current Details => Processes; current Settings => Settings
}
```

- [ ] **Step 2:** Run `cargo test -p tm-ui process_parts`. Expected: does not compile.
- [ ] **Step 3:** Implement and wire in. The sidebar's shortcut hint lists only the shown tabs.
- [ ] **Step 4:** Run `cargo test --workspace`. Expected: all pass. Run the app with `active_layout` set to `"simple"` in `ui-state.json`: two tabs, three columns, Search and End task only, and typing still searches.
- [ ] **Step 5:** Commit `feat(ui): draw toolbar, menu and tabs from the active layout`.

---

### Task 7: Layout switcher and Settings

**Files:** Create `crates/tm-ui/src/layout_switcher.rs`. Modify `crates/tm-ui/src/lib.rs` (page headers, `settings_view`, `reset_layout`, `reset_all_settings`, `ModalState`).

**Interfaces:**
- Consumes: `LayoutSet`, `SwitcherPosition`, `update_layouts`, `view_after_layout_change`.
- Produces: `SpikeApp::switch_layout(&mut self, id: &str, cx)`, `SpikeApp::new_layout(&mut self, window, cx)`, `render_switcher(app, compact, cx) -> Option<AnyElement>` for each position, `layouts_settings(app, cx) -> Vec<AnyElement>`, and `ModalState::ConfirmReset { all: bool }`.

- [ ] **Step 1: Write failing tests** in `layout_switcher.rs`

```rust
#[test] fn unknown_positions_fall_back_to_the_sidebar() { /* from_pref("elsewhere") == Sidebar; each value round-trips */ }
#[test] fn resetting_everything_keeps_the_users_own_layouts() {
    // pure helper reset_all(set: &mut LayoutSet): user layout remains; edited full is back to original; missing simple returns
}
```

- [ ] **Step 2:** Run `cargo test -p tm-ui layout_switcher`. Expected: does not compile.
- [ ] **Step 3:** Implement the switcher.
  - Sidebar: `Layout: <name>` above Settings, opening a menu upward. When compact, an icon (`\u{E8A9}`) with a tooltip and accessible name.
  - Next to title: a menu button beside the title on every page, including Settings.
  - Tabs: a horizontally scrolling row above the page, with **+** and **Customize**.
  - Menu: layouts with the current one ticked, a divider, **New layout from this one**, **Customize...**. It scrolls after 10 layouts, and long names are cut with "...".
- [ ] **Step 4:** Rename the Settings section "Layout" to "Layouts". It holds the layout list (drag, **Move up**, **Move down**), Switcher position, **Customize current layout**, **Restore built-in layouts**, **Reset layout** and **Reset all settings**. Both resets open `ConfirmReset`. Texts: "Reset [name] to its original form? This can't be undone." and "Reset all settings, Full, Simple and Gaming? Layouts you made are kept. This can't be undone." Reset layout also resets Details sorting.
- [ ] **Step 5:** Run `cargo test --workspace`. Expected: all pass. In the app, check all three positions at 840 by 580 and at full size, in both themes. Switch layouts, restart, and confirm the layout, order and position are kept. **Customize...** may do nothing until Task 8.
- [ ] **Step 6:** Commit `feat(ui): add layout switcher and layout settings`.

---

### Task 8: Customize mode with the mouse

**Files:** Create `crates/tm-ui/src/customize.rs`. Modify `crates/tm-ui/src/lib.rs`, `process_table.rs`, `process_parts.rs`, `layout_switcher.rs`.

**Interfaces:**
- Consumes: `EditHistory`, all `LayoutSet` editing functions, `menu_rows`.
- Produces:

```rust
pub struct CustomizeState { pub history: EditHistory, pub selected: Option<(Area, String)>,
    pub add_open: bool, pub name_edit: Option<String>, pub menu_at: Option<Point<Pixels>> }
pub struct CommandGate { /* Sender<AppCommand>, locked: bool */ }
impl CommandGate { pub fn new(sender: Sender<AppCommand>) -> Self; pub fn set_locked(&mut self, locked: bool);
    pub fn send(&self, command: AppCommand) -> Result<(), GateError> }
pub enum GateError { Customizing, WorkerGone }
pub fn drop_index(from: usize, target: usize, after: bool) -> usize;    // final index after removal
impl SpikeApp { fn start_customizing(&mut self, cx); fn finish_customizing(&mut self, cx);
    fn edit_layout(&mut self, cx, f: impl FnOnce(&mut LayoutSet) -> Result<(), LayoutError>); }
```

Rules:
- `SpikeApp.commands` becomes a `CommandGate`, so no path can reach the action worker while customizing. The gate is the guarantee. Handlers must also select parts instead of acting.
- `edit_layout` records history only when the change succeeds and changed something. An error shows its text as a notice.
- Starting closes any menu or dialog and clears the search. Finishing clears the history, calls `mark_parts_seen`, and saves with `prune = true`. Opening Settings finishes first.
- Outside Customize mode, right-clicking a column heading, tab or toolbar part offers **Hide [label]** and **Customize...**. Hiding shows "[label] hidden." with an **Undo** button for the notice's 4 seconds. Undo restores the `LayoutSet` from before the hide, and is not offered once any other layout change has happened.
- The Processes menu always ends with a divider and **Customize...**.
- Resizing a column while customizing is one undo step per drag. Clicking a heading selects it instead of sorting.
- On Performance, Details and Services the bar adds: "Only the tabs can be changed on this page for now."

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn no_command_reaches_the_worker_while_customizing() {
    let (tx, rx) = flume::unbounded(); let mut gate = CommandGate::new(tx); gate.set_locked(true);
    assert!(matches!(gate.send(AppCommand::OpenServices), Err(GateError::Customizing))); assert!(rx.is_empty());
    gate.set_locked(false); assert!(gate.send(AppCommand::OpenServices).is_ok()); assert_eq!(rx.len(), 1);
}
#[test] fn drop_index_accounts_for_the_removed_part() {
    assert_eq!(drop_index(0, 2, false), 1); assert_eq!(drop_index(0, 2, true), 2);
    assert_eq!(drop_index(3, 1, false), 1); assert_eq!(drop_index(3, 1, true), 2); assert_eq!(drop_index(1, 1, true), 1);
}
#[test] fn failed_or_empty_edits_add_no_undo_step() { /* pure helper apply_edit(set, history, f) used by edit_layout */ }
```

- [ ] **Step 2:** Run `cargo test -p tm-ui customize`. Expected: does not compile.
- [ ] **Step 3:** Implement the gate, state, bar (name field, **+ Add**, **Undo**, **Reset**, **Delete layout**, **Done**; it wraps when narrow) and × buttons.
- [ ] **Step 4:** Implement dragging with GPUI's `on_drag`, `drag_over` and `on_drop`, using a payload type holding `(Area, id)` so a part can only land in its own area. Show a 2 px insertion line in color `0x4c9be8`.
- [ ] **Step 5:** Implement **+ Add**, grouped Columns, Toolbar, Menu items, Tabs, with "New" beside parts from `new_parts()`, and the editable process menu.
- [ ] **Step 6:** Run `cargo test --workspace`. Expected: all pass. In the app: hide, move and add back one part in every area; rename, delete and undo a layout; try to remove the last tab and last identity column; click End task while customizing and confirm nothing ends.
- [ ] **Step 7:** Commit `feat(ui): add Customize mode`.

---

### Task 9: Customize mode with the keyboard

**Files:** Modify `crates/tm-ui/src/customize.rs` and `handle_key` in `crates/tm-ui/src/lib.rs`.

**Interfaces:**
- Consumes: `CustomizeState`, `edit_layout`.
- Produces:

```rust
pub enum CustomizeKey { Next, Previous, MoveBack, MoveForward, Remove, Undo, Finish, CloseLayer, NameInput, Activate, Ignore }
pub fn customize_key(key: &str, control: bool, shift: bool, editing_name: bool, layer_open: bool) -> CustomizeKey;
pub fn part_order(content: &LayoutContent) -> Vec<(Area, String)>;     // tabs, toolbar, columns, then menu
```

Rules: Ctrl+E starts Customize mode from any page except Settings when no dialog is open, and is shown as a hint beside **Customize...**. `handle_key` calls `customize_key` before anything else while customizing and always returns, so typing never searches and Delete never ends a task. Left and Up move back, Right and Down move forward. Esc first closes an open menu or the name field, then finishes. Tab goes through the Customize bar's controls, then the parts. Enter or Space activates the selected control. After Remove, the next part is selected.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn keys_edit_the_layout_instead_of_acting() {
    // delete => Remove; ctrl+z => Undo; "a" => Ignore; escape => Finish; escape with layer_open => CloseLayer;
    // delete with editing_name => NameInput; shift+tab => Previous; ctrl+1 => Ignore; space => Activate
}
#[test] fn every_visible_part_can_be_reached() { /* part_order(Full) has the four areas' visible counts summed */ }
```

- [ ] **Step 2:** Run `cargo test -p tm-ui customize`. Expected: does not compile.
- [ ] **Step 3:** Implement, with a visible focus outline and an `aria_label` such as "CPU column, 5 of 9" on each part.
- [ ] **Step 4:** Run `cargo test --workspace`. Expected: all pass. In the app, repeat Task 8's manual check without the mouse.
- [ ] **Step 5:** Commit `feat(ui): make Customize mode usable from the keyboard`.

---

### Task 10: Collect only what the layout needs

**Files:** Modify `crates/tm-win/src/collector.rs`, `crates/tm-win/src/pdh.rs`, `crates/tm-app/src/main.rs`, `crates/tm-ui/src/lib.rs`.

**Interfaces:**
- Consumes: `LayoutContent::needs`, `DataNeeds`.
- Produces:
  - `WindowsCollector::new(needs: DataNeeds)` and `collect(&mut self, needs: DataNeeds)`
  - `Collection { system, processes, collected: DataNeeds }`
  - `PdhSampler::set_needs(&mut self, needs: DataNeeds)` and `PdhSampler::ready(&self) -> DataNeeds`
  - `tm_ui::run(snapshots, commands, results, refresh_interval, data_needs: Arc<AtomicU32>)`

Rules:
- The UI stores `active.content.needs().bits()` at startup, before the sampler thread starts (load layouts in `run_gui` through a small `tm_ui::initial_needs()`), and after every layout change. The sampler reads it before each collection. `--dump` uses `DataNeeds::ALL`.
- GPU and PRIVATE_RAM: add or remove their PDH counters (`PdhRemoveCounter`). Report them as collected only after two collections since being added.
- SERVICES: skip `ServiceCatalog::snapshot`. PROCESS_NETWORK: stop the ETW session when dropped and start it when needed, once per change.
- DETAILS: skip thread counts, handle count, priority, user and architecture. COMMAND_LINE: skip the command line. Cache these separately, so turning one on later still fills in processes that were already running.
- If a private RAM counter is skipped, the value is `None`. The fallback to the full figure applies only when it was requested but unavailable.
- The Details dialog and Copy details show "Not collected in this layout" for values whose need is not in `Snapshot::collected`.
- When the layout does not show Network, Settings says "Off because the current layout doesn't show Network." instead of "Starting...".

- [ ] **Step 1: Write failing tests**

```rust
// collector.rs
#[test] fn skipped_data_is_absent_not_zero() {
    // new(NONE), collect(NONE): own process has private RAM None, gpu None, user None, command line None; services empty;
    // collected == NONE; name, pid, cpu time and full working set still present
}
#[test] fn data_returns_for_processes_already_running() {
    // the same collector, then collect(ALL) three times with 100 ms pauses: command line, architecture and private RAM are Some;
    // collected contains PRIVATE_RAM and DETAILS
}
// lib.rs (tm-ui)
#[test] fn copied_details_say_when_something_was_not_collected() {
    // process_details(&process, DataNeeds::NONE) contains "GPU: Not collected in this layout" and "Threads: Not collected in this layout"
}
```

- [ ] **Step 2:** Run `cargo test --workspace`. Expected: does not compile.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test --workspace`. Expected: all pass. In the app: switch from Simple without Performance to Full. New columns show "..." and then values within about two refreshes, and never 0 first.
- [ ] **Step 5:** Commit `perf: collect only the data the active layout shows`.

---

### Task 11: Measure and document

**Files:** Create `docs/measurements/customize-mode.md`. Modify `README.md`.

- [ ] **Step 1:** Build v0.1.1 (`git worktree add` at tag `v0.1.1` in a temporary folder, removed afterwards) and this branch, both with `cargo build --release`.
- [ ] **Step 2:** On the same PC, at the same window size, with 1s refresh and not elevated, let each run for 60 seconds, then sample 60 seconds of CPU time and private working set. Do three runs each for v0.1.1, Full, Simple, Gaming, and Simple with only the Processes tab. Use a separate `LOCALAPPDATA` folder for each, so the user's own settings are never touched. Ask before closing a copy of Oxet the user has open.
- [ ] **Step 3:** Record every run and the medians. Pass means every layout is under 50 MB, Full's median is no higher than v0.1.1's highest run for both measures, and Simple with only Processes uses less CPU than Full. If any part fails, record it and report it before going on. Do not adjust the target.
- [ ] **Step 4:** If skipping one kind of data saves nothing measurable, remove that skip, as the spec allows, and note it.
- [ ] **Step 5:** Update the README: layouts, Customize mode, new columns, RAM wording, saved files, and the measured numbers.
- [ ] **Step 6:** Walk through the spec's "Done when" list and "What cannot be removed" rules in the release build, by mouse and by keyboard, in both themes, at 840 by 580 and at full size. Also start it once with a copy of v0.1.1's settings to confirm the update carries over widths and sorting.
- [ ] **Step 7:** Commit `docs: document layouts and record resource use`.
