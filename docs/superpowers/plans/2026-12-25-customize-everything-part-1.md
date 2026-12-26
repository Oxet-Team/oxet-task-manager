# Customize Everything, Part 1 Implementation Plan

**Goal:** Let people customize the tab bar, Performance, Details and Services, always get hidden parts back, and fix the ten known bugs.

**Architecture:** The catalog in `tm-core` gains one `Area` per customizable list on every page. A layout stores its part lists in a map keyed by `Area`, so hide, move, add back, undo and reset work on new pages without new rules. Settings that are not lists (sides, sizes, devices) are small typed values next to the map. `tm-ui` draws each page from those lists with the existing `editable` wrapper.

**Tech Stack:** Rust 1.100 (edition 2024), GPUI 0.3.0, serde_json, `windows`.

**Spec:** [Customize everything](../specs/2026-12-25-customize-everything-design.md)

Part 2 (own commands and AI tools) gets its own plan after this one, because it is separate code with separate safety rules.

## Global Constraints

- `tm-core` stays free of Windows, GPUI and serde. Windows calls stay in `tm-win`.
- No new dependencies, telemetry or network use.
- Works at 840 by 580 with the tabs on any side, in Dark and Light.
- Private working set stays under 50 MB. Full is no heavier than v0.2.0 beyond normal variation. If something needs noticeably more RAM, stop and ask before removing it.
- Layouts saved by v0.2.0 look the same after the update and are never reported as damaged.
- No process or service action can run while customizing.
- Every commit uses `git commit -s` and passes `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. No tool credits anywhere.

## Review Focus

- A v0.2.0 layout with hidden parts opens with those parts still hidden and every new page complete, not empty.
- A disk or adapter is unplugged, then plugged back in: its own setup returns, and the page never points at a missing device.
- Every part in the catalog, hidden and added back, returns in every layout, including when its page is hidden.
- A process tree containing a reused PID, or a process with an unknown start time, never includes an unrelated process.
- The tabs on the bottom or right, in the smallest window, still show Settings.

---

### Task 1: Never end the wrong process

**Files:** Create `crates/tm-core/src/tree.rs`. Modify `tm-core/src/{lib,group}.rs`, `tm-ui/src/lib.rs`, `tm-win/src/actions.rs`.

**Interfaces:**
- Produces: `is_child_of(child: &ProcessSnapshot, parent: &ProcessSnapshot) -> bool`; `process_tree<'a>(processes: &'a [ProcessSnapshot], roots: &[ProcessKey]) -> Vec<&'a ProcessSnapshot>`, first root first, then the rest in snapshot order.

- [ ] Tests in `tree.rs`: `a_reused_parent_pid_is_not_a_parent` (child started before the "parent"), `unknown_start_times_are_left_out_of_a_tree` (either side 0), `a_tree_includes_grandchildren_once`, `a_pid_cycle_ends`. In `group.rs`: `helpers_with_an_unknown_start_time_stay_separate`. In `actions.rs`: `a_process_without_a_known_start_time_is_not_ended`. Run them and see them fail.
- [ ] Implement. A child needs both start times known, `parent.start <= child.start`, and a matching PID. `same_name_root` uses `is_child_of`. `tree_targets_for` and `tree_targets_for_process` use `process_tree`.
- [ ] `validate_identity` refuses a start time of 0: "Windows did not say when NAME (PID n) started, so Oxet cannot be sure it is the same process." plus "Try running Oxet Task Manager as administrator." when not elevated. It applies to Efficiency mode too.
- [ ] Full checks pass. Commit `fix: never treat an unrelated process as part of a tree`.

### Task 2: One list per area, and safe loading of old layouts

**Files:** Modify `tm-core/src/{parts,layout,lib}.rs`, `tm-ui/src/layout_store.rs` and the callers of `content.tabs/columns/toolbar/menu`.

**Interfaces:**
- Produces:
  - `enum DeviceKind { Cpu, Ram, Disk, Network, Gpu }`, `enum Page { Processes, Performance, Details, Services }`
  - `Area` gains `Bar, DetailsColumns, DetailsToolbar, DetailsMenu, ServicesColumns, ServicesToolbar, PerformanceToolbar, Sections(DeviceKind), Graphs(DeviceKind), Numbers(DeviceKind)`; `Area::key(self) -> &'static str`, `Area::from_key(&str) -> Option<Area>`, `Area::page(self) -> Option<Page>`
  - `PartSpec` gains `about: &'static str`, a short plain description
  - `LayoutContent { parts: BTreeMap<Area, Vec<String>>, widths: BTreeMap<Area, BTreeMap<String, f32>>, sort, details_sort: SavedSort, name_auto_grow, tab_bar: TabBar, performance: PerformanceSetup }`
  - `LayoutSet::set_width(area, column, width)`

- [ ] Tests: `area_keys_round_trip`, `every_part_has_a_description`, `every_part_can_be_hidden_and_added_back` (loops over the catalog, allowing only the documented refusals), `a_v0_2_0_layout_keeps_its_choices_and_gets_todays_pages` (fixture JSON copied from a v0.2.0 file with hidden parts), `an_edited_layout_is_not_emptied_by_new_areas`, `new_pages_survive_a_round_trip`. See them fail.
- [ ] Implement. A missing area is filled from the catalog's default for that area; an area that is present but empty stays empty. New file fields use `serde(default)`, so the file version stays 1.
- [ ] Rules in `hide`: `LastDetailsIdentityColumn` for Name and PID on Details ("Keep Name or PID, so rows can be told apart."), and `ServiceName` for Name on Services ("Keep Name, so services can be told apart.").
- [ ] `needs()` counts Details columns only when the Details tab is shown. `DETAILS` is needed by User name, Priority, Threads, Handles, Platform and Architecture; Command line and RAM keep their own flags.
- [ ] On the first start, the saved Details sort, Tab view / View all and "Show all adapters" are copied into every layout.
- [ ] Full checks pass. Commit `feat(core): describe every page in the parts list`.

### Task 3: Shared table, Details and Services

**Files:** Create `tm-ui/src/{data_table,details_page,services_page,search_box}.rs`. Modify `tm-ui/src/{lib,process_table,process_parts,customize}.rs`.

**Interfaces:**
- Consumes: Task 2 areas and widths.
- Produces: `search_box(which: SearchField, …)`, used by all three pages; `column_style(area, id)`; `editable` working for any area; Customize mode opening on every page; `+ Add` limited to the open page, the tabs and the tab bar.

- [ ] Tests: `every_details_and_services_column_has_a_value_and_width`, `hidden_details_sort_column_falls_back`, `a_hidden_search_appears_while_searching` for each page, `add_lists_only_the_open_page_and_tabs`, `service_buttons_do_nothing_while_customizing`. See them fail.
- [ ] Move the two pages out of `lib.rs` and draw them from the layout. Headers, resizing, dragging and right-click hiding reuse the Processes code.
- [ ] Remove `page_shield` once every page is safe while customizing; Performance keeps it until Task 5.
- [ ] Check in the running app with a separate settings folder. Commit `feat(ui): customize Details and Services`.

### Task 4: Tabs on any side

**Files:** Create `tm-ui/src/tab_bar.rs`. Modify `tm-ui/src/{lib,layout_switcher,layout_store,customize}.rs`, `tm-core/src/layout.rs`.

**Interfaces:**
- Produces: `TabBar { side: Side, style: TabStyle }`, `enum Side { Left, Right, Top, Bottom }`, `enum TabStyle { IconsAndText, Icons, Text }`, `LayoutSet::set_tab_bar(TabBar)`.

- [ ] Tests: `the_tab_bar_belongs_to_the_layout`, `side_and_style_survive_a_restart`, `the_page_gets_the_full_width_when_tabs_are_on_top` (table width calculation), `narrow_side_bars_show_icons_unless_text_only`. See them fail.
- [ ] Implement. Settings sits outside the scrolling part of the bar on every side. "Sidebar" as a switcher position is shown as "With the tabs" and keeps its saved value.
- [ ] Position and style can be chosen from the Customize bar, a right-click on the bar and Settings, by mouse and keyboard.
- [ ] Check all four sides at 840 by 580 and at full size, in both themes. Commit `feat(ui): put the tabs on any side`.

### Task 5: Performance

**Files:** Create `tm-core/src/devices.rs`, `tm-ui/src/performance_page.rs`. Modify `tm-core/src/layout.rs`, `tm-ui/src/{lib,customize,layout_store}.rs`.

**Interfaces:**
- Produces:
  - `PerformanceSetup { list_side: ListSide, view_all, show_all_adapters, order: Vec<String>, hidden: BTreeSet<String>, added: BTreeSet<String>, hidden_kinds: BTreeSet<DeviceKind>, graph_size: BTreeMap<DeviceKind, GraphSize>, own: BTreeMap<String, DeviceSetup> }`
  - `DeviceRef { key: String, kind: DeviceKind, extra: bool }`
  - `PerformanceSetup::arrange(&self, present: &[DeviceRef]) -> Vec<String>`
  - `enum Scope { Shared, Device(String) }` passed to every Performance edit
- [ ] Tests: `a_new_device_appears_after_its_own_type`, `a_hidden_type_hides_new_devices_too`, `an_adapter_left_out_by_default_can_be_added`, `the_last_device_stays`, `an_unplugged_device_keeps_its_setup`, `a_shared_change_skips_devices_with_their_own_setup`, `only_this_disk_copies_the_shared_setup_once`, `using_the_shared_setup_again_can_be_undone`. See them fail.
- [ ] Implement the rules in `tm-core`, then draw the page from them. Remove `page_shield`.
- [ ] Use the most stable identity Windows gives for each device; record which in a comment.
- [ ] GPU counters stop when no shown column or device needs them.
- [ ] Check in the running app. Commit `feat(ui): customize Performance and single devices`.

### Task 6: Hidden parts list

**Files:** Create `tm-ui/src/hidden_parts.rs`. Modify `tm-core/src/layout.rs`, `tm-ui/src/lib.rs`.

**Interfaces:**
- Produces: `LayoutContent::hidden_parts(&self) -> Vec<&'static PartSpec>`; `LayoutSet::add_back(area, id)`, which also shows the page's tab.

- [ ] Tests: `adding_back_a_part_brings_its_page_back`, `the_list_is_empty_only_when_nothing_is_hidden`, `a_returning_part_keeps_its_width`. See them fail, then implement with a search box, page headings and keyboard use.
- [ ] Commit `feat(ui): list everything hidden and add it back`.

### Task 7: The other eight bugs

- [x] `[System Process]` (PID 0) shows no RAM of its own. Test in `tm-win`: `the_idle_process_does_not_report_the_total`.
- [x] `LayoutStore::save` tries every layout and returns the first error. Test: `one_unwritable_layout_does_not_stop_the_others`.
- [x] Keyboard focus scrolls the selected part and the **+ Add** highlight into view (checked in the app).
- [x] The title switcher works on every page while customizing (checked in the app).
- [x] Clicking a column edge adds no undo step. Test: `a_resize_without_movement_adds_no_undo_step`.
- [x] New parts are labelled on unedited built-ins. Test: `parts_new_to_a_built_in_are_labelled`.
- [x] Loading gives duplicate names a number. Test: `repaired_files_never_share_a_name`.
- [x] One commit per bug, each with its test seen failing first where a test is possible.

### Task 8: Check, measure and review

- [x] Run everything under "Done when" in the spec that belongs to this part, by mouse and keyboard, at 840 by 580 and full size, in both themes.
  - [ ] Still to do: try it as administrator, and run the installer over v0.2.0.
- [x] Measure Full, Simple and Gaming against v0.2.0 and record it in `docs/measurements/customize-everything.md`.
- [x] Update the README.
- [x] One independent review of the whole branch, then one fix pass.
