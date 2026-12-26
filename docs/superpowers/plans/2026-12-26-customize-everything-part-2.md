# Customize Everything, Part 2 Implementation Plan

**Goal:** Let people add their own commands to the menus and toolbars of Processes and Details, and let an AI tool they already use customize Oxet once they turn that on.

**Architecture:** The rules live in `tm-core` as plain values: what a command may contain, what it turns into for one process, and what an AI request may change. `tm-win` starts commands with the right rights. Commands join the parts list, so hiding, moving, adding back and undo work on them without new code. For AI tools, `oxet-task-manager.exe --mcp` speaks MCP on its input and output and passes each request through a private pipe to the open Oxet, which applies it with the same rules as Customize mode.

**Tech Stack:** Rust 1.100 (edition 2024), GPUI 0.3.0, serde_json, `windows`. MCP versions 2026-07-28 (no handshake) and 2025-11-25, 2025-06-18 and 2024-11-05 (with `initialize`).

**Spec:** [Customize everything](../specs/2026-12-25-customize-everything-design.md), sections "Your own commands" and "Let AI tools customize Oxet". [Part 1](2026-12-25-customize-everything-part-1.md) is finished.

## Global Constraints

- `tm-core` stays free of Windows, GPUI and serde. Windows calls stay in `tm-win` and `tm-net`.
- No new outside dependencies, telemetry or network use. The MCP part is small enough to write by hand.
- With the AI switch off, nothing listens and there is no extra thread. Private working set stays under 50 MB. If something needs noticeably more RAM, stop and ask before removing it.
- Nothing runs while customizing. Unapproved commands never run and are shown only under "Waiting for your OK".
- Layouts from v0.2.0 and from Part 1 look the same after the update.
- Works at 840 by 580, in Dark and Light, by mouse and by keyboard.
- AI tools are named only where people connect them. No tool credits anywhere.
- Every commit uses `git commit -s` and passes `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. Each new test is seen failing first. Nothing is pushed.

## Decisions this plan makes

These are not in the design. Say so if one is wrong.

- **Shells count as batch files.** The design lets batch files use only `{pid}`. The same goes for `cmd`, `powershell`, `pwsh`, `bash`, `sh`, `wsl`, `wt`, `wscript`, `cscript` and `mshta`, because they also read their options as commands. A program could otherwise name itself so that a shell runs its name.
- **A program is saved with its full path.** Typing `notepad` finds it once, when saving. A different `notepad.exe` that appears later is never picked up.
- **Commands get random IDs.** A layout from another PC can then never point at one of your commands by accident.
- **If Oxet runs as administrator and Windows gives no normal rights,** a normal command does not start. It never falls back to administrator.
- **AI tools wait while you customize.** Their request is refused with "Try again when they are done", so a layout never changes under your hands.
- **Limits for AI tools:** 50 layouts in total, 20 commands waiting, 200 changes and 1 MB per request.

## Review Focus

- A process called `a" & calc & ".exe` or `$(calc).exe`: its name arrives as one plain value, or the command is refused. (Task 1)
- The process ends while its menu is open, and Windows gives its PID to another program: the command does not run. (Task 2)
- Oxet runs as administrator: a normal command does not get administrator rights. (Task 2)
- A layout that mentions a command from another PC opens normally, and the mention survives saving. (Task 3)
- An AI request with one impossible change among good ones changes nothing and says which one. (Task 5)

---

### Task 1: What a command is

**Files:** Create `crates/tm-core/src/own_command.rs`. Modify `tm-core/src/lib.rs`.

**Interfaces:**
- Produces:
  - `OwnCommand { id, name, program, options, folder: String, ask: bool, admin: bool, approval: Approval }`
  - `enum Approval { Approved, Waiting { from: String, replaces: Option<String> } }`
  - `OwnCommand::check(&self) -> Result<(), CommandError>`, `OwnCommand::needs_process(&self) -> bool`
  - `CommandTarget { process: ProcessTarget, path: Option<String> }`
  - `OwnCommand::prepare(&self, target: Option<&CommandTarget>) -> Result<Prepared, CommandError>`
  - `Prepared { program: String, arguments: Vec<String>, folder: Option<String> }`, `Prepared::command_line(&self) -> String`
  - `CommandError`, with a sentence for each case through `Display`

- [ ] Tests, seen failing: `names_have_1_to_30_characters`, `a_program_needs_a_full_path`, `options_split_at_spaces_outside_quotes`, `an_open_quote_is_refused`, `values_fill_in_after_splitting` (`--in "{path}"` with a path containing spaces and quotes stays two arguments), `a_hostile_name_stays_one_value` (the two names from Review Focus), `other_braces_are_left_alone` (`{1234}`), `shells_and_batch_files_only_take_the_pid` (every name above, `.bat`, `.cmd`, any case), `a_name_that_looks_like_an_option_is_refused` (an argument that starts with `{name}`, and a process called `-x.exe`), `an_unknown_path_is_refused`, `a_waiting_command_cannot_be_prepared`, `the_command_line_quotes_backslashes_and_quotes`.
- [ ] Implement. Split the options first, then replace `{pid}`, `{name}`, `{path}` and `{folder}` inside each argument, then quote by the rules of `CommandLineToArgvW`. An empty `folder` means the program's own folder.
- [ ] Full checks pass. Commit `feat(core): describe a command of your own`.

### Task 2: Start it with the right rights

**Files:** Create `crates/tm-win/src/own_command.rs`. Modify `tm-core/src/command.rs`, `tm-win/src/{actions,process_list,lib}.rs`.

**Interfaces:**
- Consumes: `Prepared` and `ProcessTarget`.
- Produces:
  - `AppCommand::RunOwn { name: String, prepared: Prepared, target: Option<ProcessTarget>, admin: bool, confirmed: bool }`
  - `tm_win::find_program(typed: &str) -> Option<String>`, which looks in `PATH` for `.exe`, `.com`, `.bat` and `.cmd` and never in the current folder
  - `process_list::start_time(pid: u32) -> Option<u64>`
  - `enum Rights { Same, Normal, Administrator }`, `rights(admin: bool, elevated: bool) -> Rights`

- [ ] Tests, seen failing: `rights_follow_the_command_not_oxet` (all four cases), `administrator_needs_a_confirmation`, `a_reused_pid_stops_the_command`, `an_ended_process_stops_the_command`, `windows_reads_back_the_same_arguments` (`command_line` through `CommandLineToArgvW`, with the hostile names), `programs_are_not_looked_up_in_the_current_folder`, `a_missing_program_says_so`.
- [ ] Implement. `Same` uses `CreateProcessW`. `Administrator` uses `ShellExecuteExW` with `runas`. `Normal` takes the token of the desktop's Explorer, checks that it is not elevated, and uses `CreateProcessWithTokenW`; without such a token it returns "Windows did not allow starting this without administrator rights, so Oxet did not start it." A batch file is started as `cmd.exe /d /s /c ""file" options"`, with `cmd.exe` from the Windows folder.
- [ ] The start time is compared right before starting. It comes from the process list, so protected processes work too.
- [ ] Full checks pass. Commit `feat: start your own commands`.

### Task 3: Save commands and make them parts

**Files:** Create `crates/tm-ui/src/command_store.rs`. Modify `tm-core/src/{parts,layout}.rs`, `tm-ui/src/hidden_parts.rs`.

**Interfaces:**
- Consumes: `OwnCommand`.
- Produces:
  - `CommandStore::load(path) -> CommandStore`, `.all() -> &[OwnCommand]`, `.put(OwnCommand)`, `.delete(id)`, `.save() -> io::Result<()>`, for `commands.json` (`{"version": 1, "commands": [...]}`) next to `ui-state.json`
  - `COMMAND_AREAS: [Area; 4]` = `Menu`, `DetailsMenu`, `Toolbar`, `DetailsToolbar`
  - `set_own_part(id: &str, name: &str)`, `forget_own_part(id: &str)`, `own_parts(area: Area) -> Vec<&'static PartSpec>`; `part(area, id)` also finds IDs that start with `command:`

- [ ] Tests, seen failing: `an_own_part_can_be_hidden_moved_and_added_back` in all four areas, `a_command_from_another_pc_is_skipped_and_kept` (survives a save), `reset_hides_commands_but_keeps_them`, `commands_survive_a_restart`, `a_damaged_file_is_kept_aside` (as `commands.damaged.json`), `ids_are_never_reused`, `a_waiting_command_is_no_part`.
- [ ] Implement. The interface uses `&'static PartSpec` everywhere, so an own part is allocated once per name and kept until Oxet closes. That is under 1 KB for each name a command has had. The catalog itself does not change, and `CATALOG_REVISION` stays 2.
- [ ] In Settings > Hidden parts, a command is listed only when no area shows it. **Add back** puts it in the Processes menu. The **+** of each of the four areas lists every command that area does not show.
- [ ] Full checks pass. Commit `feat: keep your own commands with the other parts`.

### Task 4: Add, run, edit and delete commands in the app

**Files:** Create `tm-ui/src/{text_field,command_dialog,own_commands}.rs`. Modify `tm-ui/src/{lib,customize,process_parts,details_page,toolbar}.rs`.

**Interfaces:**
- Consumes: Tasks 1 to 3.
- Produces: `TextField { text, caret, selected }` with `handle_key(&KeyDownEvent) -> bool` and paste; `ModalState::Command(CommandDraft)`, `ModalState::RunOwn { .. }`, `ModalState::DeleteCommand { id }`; `SpikeApp::run_own(id, target, window, cx)`.

```text
+-- New command ------------------------------------------+
| Name          [Open in Notepad                      ]   |
| Program       [C:\Windows\notepad.exe     ] [Browse…]   |
| Options       ["{path}"                             ]   |
|               Fills in {pid} {name} {path} {folder}     |
| Start folder  [                           ] [Browse…]   |
| [ ] Ask before running   [ ] Run as administrator       |
|                                                         |
| Runs: C:\Windows\notepad.exe "C:\Apps\demo.exe"         |
|                                   [Cancel]  [Add]       |
+---------------------------------------------------------+
```

- [ ] Tests, seen failing: `a_field_types_pastes_and_deletes`, `the_preview_is_what_runs` (same `Prepared`), `a_group_uses_its_main_process`, `a_command_without_a_process_works_with_nothing_selected`, `a_command_with_one_is_disabled_without_a_selection`, `administrator_always_asks` (even with "Ask before running" off), `commands_get_their_own_divider`, `no_own_command_runs_while_customizing`.
- [ ] Implement. **New command…** is the last row of the **+** and of **Add here** in the four areas, and the new command lands at that spot. Right-clicking a command while customizing adds **Edit command…** and **Delete command…**. Settings gets **Your commands** with New, Edit and Delete. Undo never brings a deleted command back, so deleting asks first.
- [ ] The preview uses the selected process, or an example when nothing is selected. Problems appear under the field, in the words of `CommandError`. A command shows the same icon in every toolbar and its name as tooltip.
- [ ] Try it in the running app with a separate settings folder: all four areas, 840 by 580, both themes, only the keyboard.
- [ ] Commit `feat(ui): add your own commands to menus and toolbars`.

### Task 5: What an AI tool may change

**Files:** Create `crates/tm-core/src/assist.rs`. Modify `tm-core/src/{lib,layout}.rs`.

**Interfaces:**
- Produces:
  - `enum Edit { Hide, Show, Move, Width, Sort, Tabs, DeviceList, GraphSize, HideDevice, ShowDevice, MoveDevice, HideKind, ShowKind, ViewAll, AllAdapters, UseSharedSetup }`, each with the area, part, position or device it needs
  - `DeviceNames::new(present: &[DeviceRef], titles: Option<&BTreeMap<String, String>>)`, with real names only when the person shares them, and `alias(&self, id: &str) -> Option<&str>` ("Disk 0", "Network 1") and `id(&self, alias: &str) -> Option<&str>`
  - `change_layout(set: &LayoutSet, layout: Option<&str>, edits: &[Edit], devices: &DeviceNames) -> Result<Changed, AssistError>`
  - `create_layout(set, name: &str, copy_of: Option<&str>, edits, devices)`, `rename_layout(set, layout, name)`, `switch_layout(set, layout)`, all returning `Result<Changed, AssistError>`
  - `Changed { set: LayoutSet, layout: String, ignored: Vec<String> }`; `AssistError`, with a sentence the tool can act on through `Display`
  - `LayoutSet::restore(&mut self, layout: Layout)`

- [ ] Tests, seen failing: `one_impossible_edit_changes_nothing` (the last tab, as edit 3 of 5; the error names edit 3), `unknown_parts_are_ignored_and_listed`, `another_layout_can_change_without_switching`, `an_unknown_layout_lists_the_ones_there_are`, `names_follow_the_same_rules_as_typing`, `there_is_a_limit_on_layouts_and_edits`, `devices_are_known_only_by_alias` (no device ID or title in any answer or error), `shared_names_appear_next_to_the_alias`, `a_missing_device_is_refused`, `restoring_brings_back_a_deleted_layout`.
- [ ] Implement on a copy of the `LayoutSet`, with the functions Customize mode already uses. There is no edit for deleting a layout, ending processes, services, running commands or other settings, so none can be asked for.
- [ ] Full checks pass. Commit `feat(core): rules for changes from an AI tool`.

### Task 6: A private line to the open Oxet

**Files:** Create `crates/tm-net/src/pipe_io.rs` and the crate `crates/tm-mcp` with `src/{lib,link}.rs`. Modify `tm-net/src/{pipe,lib}.rs`, `Cargo.toml`.

**Interfaces:**
- Produces:
  - `pipe_io`: handle, pipe creation, waiting, and reading and writing with a deadline, moved out of `pipe.rs`. The network helper behaves as before and its tests stay unchanged.
  - `Listener::start(requests: Sender<Incoming>) -> Result<Listener, u32>`; dropping it stops listening and closes every connection
  - `Incoming { session: u64, from: String, body: serde_json::Value, reply: Sender<serde_json::Value> }`
  - `Link::connect(from: &str) -> Result<Link, LinkError>`, `Link::ask(&mut self, body: Value) -> Result<Value, LinkError>`

- [ ] Tests, seen failing: `a_request_gets_its_answer`, `nothing_can_connect_after_the_listener_stops`, `an_open_connection_ends_with_the_listener`, `a_pipe_owned_by_someone_else_is_not_used`, `a_message_over_1_mb_is_refused`, `a_silent_oxet_is_not_waited_for` (5 seconds), `another_version_says_to_restart_the_tool`.
- [ ] Implement. The pipe is `\\.\pipe\OxetTaskManager-<user SID>-<session>`. Only that Windows user and SYSTEM may open it, other computers are refused, and it is created as the first instance. Its owner is set to the user, and the other side checks that owner before sending anything, so another user cannot pose as Oxet. This also works when Oxet runs as administrator and the tool does not. Messages are a 4-byte length and JSON.
- [ ] Full checks pass, and the network helper still counts correctly. Commit `feat: a private connection for AI tools`.

### Task 7: Speak MCP

**Files:** Create `crates/tm-mcp/src/{protocol,tools}.rs`. Modify `tm-app/src/main.rs`, `tm-app/Cargo.toml`.

**Interfaces:**
- Consumes: `Link` from Task 6, `Edit` from Task 5.
- Produces:
  - `serve(input: impl BufRead, output: impl Write, link: &mut dyn Ask) -> io::Result<()>`, with `trait Ask { fn ask(&mut self, from: &str, body: Value) -> Result<Value, LinkError>; }`
  - `tools::list() -> Value` and `tools::parse(name: &str, arguments: &Value) -> Result<Request, String>`
  - `enum Request { Parts, Layouts, Change, Create, Rename, Switch, SetTheme, SuggestCommand }` with their values
  - Eight tools: `get_parts`, `read_layouts`, `change_layout`, `create_layout`, `rename_layout`, `switch_layout`, `set_theme`, `suggest_command`

- [ ] Tests, seen failing, with whole messages in and out:
  - 2026-07-28: `discover_names_the_versions`, `a_request_without_its_details_is_refused` (-32602), `an_unknown_version_lists_the_supported_ones` (-32022 with `supported` and `requested`), `every_result_says_it_is_complete` (`resultType`)
  - Older versions: `initialize_picks_a_shared_version`, `ping_is_answered`, `notifications_get_no_answer`
  - Both: `an_unknown_method_is_refused` (-32601), `a_line_that_is_not_json_does_not_end_it` (-32700), `the_tool_list_never_changes`, `a_wrong_argument_explains_itself` (`isError` with the field and what it accepts), `a_closed_oxet_explains_itself`, `it_ends_when_the_input_closes`, `only_messages_go_to_the_output`, `a_client_name_cannot_break_the_notice` (one line, 40 characters)
- [ ] Implement. `initialize` selects the older behavior for that process; requests carrying `_meta` with a version use the new one. `--mcp` opens no window, checks no single-instance lock and ends when its input closes.
- [ ] When Oxet cannot be reached, the tool gets: "Oxet is not open, or AI tools are off. Ask the person to open Oxet and turn on Settings > AI tools > Let AI tools customize Oxet." Oxet is never started by a tool.
- [ ] Full checks pass. Commit `feat: let AI tools connect through MCP`.

### Task 8: The person stays in charge

**Files:** Create `tm-ui/src/ai_tools.rs`. Modify `tm-ui/src/{lib,customize,layout_store,command_dialog}.rs`.

**Interfaces:**
- Consumes: Tasks 3 to 7.
- Produces: `UiPrefs` fields `ai_tools: bool` and `ai_device_names: bool`, both off; `AiSession { id, from, started, before: LayoutSet, steps: Vec<(LayoutSet, ThemeMode)> }`; layouts from before the last session in the folder `before-ai`, through the existing `LayoutStore`.

```text
AI TOOLS
Let AI tools customize Oxet                                      [Off]
  A tool you connect can change layouts and the theme. It cannot end
  apps, run commands or see what is running.
Share the names of disks and adapters                            [Off]
Connect a tool    [OpenCode] [Claude Code] [DeepSeek Harness] [Other]
  opencode mcp add --global oxet -- "C:\…\oxet-task-manager.exe" --mcp   [Copy]
Waiting for your OK
  Open in Notepad, from OpenCode                       [Look at it]
Last change: OpenCode, 14:05          [Undo last change] [Restore layouts…]
```

- [ ] Tests, seen failing: `nothing_listens_while_the_switch_is_off`, `turning_it_off_ends_open_connections`, `one_request_is_one_undo_step` (three requests, three undos, theme included), `undo_never_discards_your_own_later_changes`, `a_new_session_keeps_the_layouts_from_before_it`, `reading_does_not_start_a_session`, `requests_wait_while_customizing`, `a_suggestion_appears_nowhere_until_approved`, `changing_an_approved_command_needs_a_new_ok` (the approved one keeps working unchanged until then), `a_suggestion_can_only_be_approved_from_its_full_command`, `reset_all_settings_turns_it_off`.
- [ ] Implement. A change shows "OpenCode changed Gaming" with **Undo**. A suggestion shows "OpenCode suggests a command" with **Look at it**, which opens the command dialog from Task 4 with **Approve** and **Delete**, the full command, and who suggested it. Approving puts it in the Processes menu.
- [ ] Setup texts, with the real path of the running program filled in:
  - OpenCode: `opencode mcp add --global oxet -- "<path>" --mcp`
  - Claude Code: `claude mcp add --transport stdio --scope user oxet -- "<path>" --mcp`
  - DeepSeek Harness: an entry for `$DSH_HOME/cordis.patch.yml` with `name: '@deepseek-ai/dsh-mcp-client'`, `transport: stdio`, `command` and `args: ['--mcp']`
  - Any other tool: the program, the option `--mcp`, and "stdio"
- [ ] Try the whole page in the running app: both themes, 840 by 580, only the keyboard. Commit `feat(ui): connect AI tools and stay in charge`.

### Task 9: Try it for real, measure and review

- [ ] **Ask first.** This uses the person's own accounts for these tools and adds Oxet to their settings; both are removed again afterwards. OpenCode 2.3.2 and DeepSeek Harness 0.2.1-rc.5 are on this PC. The `claude` command is not, so it has to be installed first, or is named as not tried.
- [ ] In each tool: connect, read the layouts, change one, suggest a command, and see Undo work. Correct the setup texts if a tool wants something else.
- [ ] As administrator, with one prompt: a normal command starts without administrator rights, one marked **Run as administrator** asks, and a tool without those rights can still connect.
- [ ] Try the names from Review Focus with real processes, and end one while its menu is open.
- [ ] Measure Full and Gaming against the last Part 1 build with the switch off and on, and the RAM of the `--mcp` program. Record it in `docs/measurements/customize-everything.md`. If the switch costs anything measurable while off, or `--mcp` needs more than 10 MB, stop and tell the user.
- [ ] Update the README, and add `docs/adr/0005-ai-tools.md` on the connection and what it can never do.
- [ ] One independent review of the whole part, then one fix pass. Commit `docs: measure and describe commands and AI tools`.
