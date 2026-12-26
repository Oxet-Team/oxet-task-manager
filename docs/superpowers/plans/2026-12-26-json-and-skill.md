# JSON files and a skill: plan

**Spec:** [2026-12-26-json-and-skill-design.md](../specs/2026-12-26-json-and-skill-design.md)

**How it fits together**

- `tm-ui/src/format.rs` describes the files once, from the catalog of parts. The checks, the messages and `layout.schema.json` all come from it.
- `tm-ui/src/layout_store.rs` remembers the text of each file as it last was. A file that differs was changed outside Oxet. The same comparison runs at the start, against `last-saved.json`.
- `tm-ui/src/outside.rs` applies changes, with Undo, notices, `last-change.json` and the Settings page. It replaces `ai_tools.rs`.
- `tm-ui/src/watch.rs` waits for Windows to report a change in the folder.
- `tm-ui/src/skill.rs` writes the skill.

**Rules for every task:** the test comes first and is seen failing; `cargo fmt`, `clippy -D warnings` and all tests pass before a commit; commits are signed off, without credits to tools; nothing is pushed before the last task.

## Tasks

- [ ] **1. Format.** `check(text, &Shape) -> Result<Value, Mistake>` and `schema(&Shape) -> Value`. A `Mistake` has a line and a message. Tests: broken JSON names its line; unknown part, key and choice suggest the nearest one; wrong types; every file Oxet writes passes; the schema lists every part.
- [ ] **2. Layout files from outside.** `LayoutStore::outside(&set) -> Changes`. Tests: a changed file, a short new file, a missing field keeps its value, a taken name, the last tab, a file name Oxet cannot use, a deleted file, a broken file that the person then changes in Oxet, a file larger than 1 MB, and changes made while Oxet was closed.
- [ ] **3. Settings and commands from outside.** `settings.json`, and a fingerprint for each approved command. Tests: theme and open layout; an added or changed command waits; one removed outside stays; bad ones are explained; at most 20 wait.
- [ ] **4. Live.** Watcher, waiting while something is open, conflicts, one Undo per change, copy for Restore, `last-change.json`, `this-pc.json`. Tests: each row of the table of special cases.
- [ ] **5. Skill and Settings page.** Add, renew and remove, only in Oxet's own folder. Tests: another skill with the same name is left alone; the examples in the skill pass the checks.
- [ ] **6. Remove MCP.** The crate, `--mcp`, the pipe, and everything only they used.
- [ ] **7. PCs where everything runs as administrator.** Own commands ask every time, then run. Tests: without a confirmation they do not start.
- [ ] **8. Real app, measurements, review, documents, push.**
