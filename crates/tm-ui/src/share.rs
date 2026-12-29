//! Save a layout to a file for someone else, and add one that they sent.

use std::io;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, IntoElement, ParentElement, PathPromptOptions, Styled, div};
use tm_core::{DeviceRef, Layout, LayoutSet, one_line};

use crate::layout_store::{Found, LayoutStore, ToShare, read_file, to_share, write_safely};
use crate::outside::{OutsideNotice, folder};
use crate::{NOTICE_DURATION, SpikeApp, flat_action_button, settings_row};

/// A name for the file that every folder can hold. It would also do as a file
/// in the `layouts` folder.
fn file_name(layout: &str) -> String {
    let letters: String = layout
        .to_lowercase()
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = letters.split_whitespace().collect();
    if words.is_empty() {
        "oxet-layout.json".to_string()
    } else {
        format!("oxet-{}.json", words.join("-"))
    }
}

/// The file's own name, safe to show.
fn shown_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    one_line(&name).chars().take(60).collect()
}

/// Write a layout where the person chose, and return where it is. `own` is
/// the folder with Oxet's files.
fn save(chosen: &Path, text: &str, own: &Path) -> io::Result<PathBuf> {
    let folder = chosen.parent().unwrap_or(Path::new("")).canonicalize()?;
    if own.canonicalize().is_ok_and(|own| folder.starts_with(own)) {
        return Err(io::Error::other(
            "Oxet keeps its own files there. Choose another folder.",
        ));
    }
    let named = chosen
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("json"));
    let path = if named {
        // Windows already asked before replacing it.
        chosen.to_path_buf()
    } else {
        let name = chosen.file_name().unwrap_or_default().to_string_lossy();
        std::iter::once(format!("{name}.json"))
            .chain((2..).map(|number| format!("{name}-{number}.json")))
            .map(|name| chosen.with_file_name(name))
            .find(|path| !path.exists())
            .expect("an unused number always exists")
    };
    write_safely(&path, text)?;
    Ok(path)
}

fn saved_text(layout: &str, path: &Path, sent: &ToShare) -> String {
    let left_out = match (sent.commands, sent.devices) {
        (false, false) => "",
        (true, false) => " Your own commands are not in it.",
        (false, true) => " What you set for single disks, network adapters and GPUs is not in it.",
        (true, true) => {
            " Your own commands, and what you set for single disks, network adapters and GPUs, are not in it."
        }
    };
    format!("{layout} was saved as {}.{left_out}", shown_name(path))
}

/// The layout in a file that someone sent, or why it cannot be used.
fn read(
    path: &Path,
    found: Found,
    store: &LayoutStore,
    set: &LayoutSet,
    present: &[DeviceRef],
) -> Result<Layout, String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let reason = match found {
        Found::Text(text) => match store.read_sent(&stem, &text, set, present) {
            Ok(layout) => return Ok(layout),
            Err(mistake) => mistake.to_string(),
        },
        Found::Unusable(mistake) => mistake.to_string(),
        Found::Missing => "The file is not there anymore.".to_string(),
        Found::Busy => "Another program is using the file. Try again.".to_string(),
    };
    Err(format!("{} was not added. {reason}", shown_name(path)))
}

impl SpikeApp {
    /// Save the open layout where the person chooses.
    pub(crate) fn export_layout(&mut self, cx: &mut Context<Self>) {
        let layout = self.layouts.active();
        let name = layout.name.clone();
        let sent = match to_share(layout) {
            Ok(sent) => sent,
            Err(error) => {
                let message = format!("{name} was not saved. {error}");
                return self.show_notice(false, &message, cx);
            }
        };
        // Windows opens the folder that was used last.
        let chosen = cx.prompt_for_new_path(Path::new(""), Some(&file_name(&name)));
        cx.spawn(async move |this, cx| {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => {
                    let text = sent.text.clone();
                    // The folder can be on a slow disk or another PC.
                    let saving = async move { save(&path, &text, &folder()) };
                    let saved = cx.background_executor().spawn(saving).await;
                    saved.map_err(|error| error.to_string())
                }
                Ok(Err(error)) => Err(error.to_string()),
                Ok(Ok(None)) | Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(path) => {
                    let text = saved_text(&name, &path, &sent);
                    if sent.commands || sent.devices {
                        this.show_long_notice(true, &text, cx);
                    } else {
                        this.show_notice(true, &text, cx);
                    }
                }
                Err(error) => {
                    this.show_long_notice(false, &format!("{name} was not saved. {error}"), cx);
                }
            });
        })
        .detach();
    }

    /// Add a layout from a file the person chooses, and open it.
    pub(crate) fn import_layout(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => return,
                },
                Ok(Err(error)) => {
                    let message = format!("Windows could not show your files. {error}");
                    let _ = this.update(cx, |this, cx| this.show_notice(false, &message, cx));
                    return;
                }
                Ok(Ok(None)) | Err(_) => return,
            };
            let file = path.clone();
            let reading = async move { read_file(&file) };
            let found = cx.background_executor().spawn(reading).await;
            let _ = this.update(cx, |this, cx| this.add_sent(&path, found, cx));
        })
        .detach();
    }

    fn add_sent(&mut self, path: &Path, found: Found, cx: &mut Context<Self>) {
        let present = self.present_refs();
        let layout = match read(path, found, &self.layout_store, &self.layouts, &present) {
            Ok(layout) => layout,
            Err(message) => return self.show_long_notice(false, &message, cx),
        };
        let notice = format!("{} was added and is open now.", layout.name);
        let add = |layouts: &mut LayoutSet| {
            let id = layout.id.clone();
            layouts.restore(layout);
            layouts.switch(&id);
            Ok(())
        };
        if self.customizing() {
            // One of its undo steps.
            self.edit_layout(cx, add);
            self.show_notice(true, &notice, cx);
        } else {
            // Time to look at the new layout first.
            self.quick_edit_for(NOTICE_DURATION * 3, &notice, cx, add);
        }
    }

    /// One that takes longer to read.
    fn show_long_notice(&mut self, ok: bool, message: &str, cx: &mut Context<Self>) {
        self.show_outside_notice(ok, message, OutsideNotice::default(), cx);
    }
}

/// The row in Settings > Layouts.
pub(crate) fn share_row(cx: &mut Context<SpikeApp>) -> AnyElement {
    let buttons = div()
        .flex()
        .flex_row()
        .gap_2()
        .child(flat_action_button(
            "settings-export-layout",
            "Export…",
            true,
            cx.listener(|this, _, _, cx| this.export_layout(cx)),
        ))
        .child(flat_action_button(
            "settings-import-layout",
            "Import…",
            true,
            cx.listener(|this, _, _, cx| this.import_layout(cx)),
        ));
    settings_row(
        "Share layouts",
        "Save the current layout to a file, or add one that someone sent you. These files cannot run anything, and say nothing about your PC.",
        buttons.into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_store::tests::Folder;

    #[test]
    fn the_file_is_named_after_the_layout() {
        assert_eq!(file_name("Gaming"), "oxet-gaming.json");
        assert_eq!(file_name("  My: small/one? "), "oxet-my-small-one.json");
        // Letters that a layout folder cannot use.
        assert_eq!(file_name("Büro 2"), "oxet-b-ro-2.json");
        assert_eq!(file_name("ჩემი"), "oxet-layout.json");
    }

    #[test]
    fn a_saved_file_always_ends_in_json_and_replaces_nothing_unasked() {
        let folder = Folder::new("share-ending");
        let path = |name: &str| folder.0.join(name);
        let own = path("own");
        std::fs::create_dir_all(&own).unwrap();
        // Windows asked before it returned the name of a file that exists.
        std::fs::write(path("a.json"), "old").unwrap();
        assert_eq!(save(&path("a.json"), "new", &own).unwrap(), path("a.json"));
        assert_eq!(std::fs::read_to_string(path("a.json")).unwrap(), "new");
        // It did not ask about names with an ending that Oxet adds.
        assert_eq!(save(&path("a"), "x", &own).unwrap(), path("a-2.json"));
        assert_eq!(save(&path("v1.2"), "x", &own).unwrap(), path("v1.2.json"));
        assert_eq!(save(&path("B.JSON"), "x", &own).unwrap(), path("B.JSON"));
        assert_eq!(std::fs::read_to_string(path("a.json")).unwrap(), "new");
    }

    #[test]
    fn oxets_own_files_are_never_replaced() {
        let folder = Folder::new("share-own");
        let layouts = folder.0.join("layouts");
        std::fs::create_dir_all(&layouts).unwrap();
        for path in [layouts.join("full.json"), folder.0.join("settings.json")] {
            std::fs::write(&path, "mine").unwrap();
            let refused = save(&path, "x", &folder.0).unwrap_err().to_string();
            assert!(refused.contains("Choose another folder"), "{refused}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        }
    }

    #[test]
    fn the_notice_says_what_is_not_in_the_file() {
        let sent = |commands, devices| ToShare {
            text: String::new(),
            commands,
            devices,
        };
        let said = |commands, devices| {
            saved_text(
                "Gaming",
                Path::new("C:\\a\\g.json"),
                &sent(commands, devices),
            )
        };
        assert_eq!(said(false, false), "Gaming was saved as g.json.");
        assert_eq!(
            said(true, false),
            "Gaming was saved as g.json. Your own commands are not in it."
        );
        assert_eq!(
            said(false, true),
            "Gaming was saved as g.json. What you set for single disks, network adapters and GPUs is not in it."
        );
        assert_eq!(
            said(true, true),
            "Gaming was saved as g.json. Your own commands, and what you set for single disks, network adapters and GPUs, are not in it."
        );
    }

    #[test]
    fn a_file_that_cannot_be_used_is_named() {
        let folder = Folder::new("share-read");
        let store = LayoutStore::new(folder.0.join("layouts"));
        let set = LayoutSet::built_ins();
        let add = |name: &str, text: Option<&str>| {
            let path = folder.0.join(name);
            if let Some(text) = text {
                std::fs::write(&path, text).unwrap();
            }
            read(&path, read_file(&path), &store, &set, &[])
        };
        assert_eq!(
            add("gone.json", None).unwrap_err(),
            "gone.json was not added. The file is not there anymore."
        );
        let broken = add("broken.json", Some("{\n\"content\": [}")).unwrap_err();
        assert!(broken.starts_with("broken.json was not added. Line 2: This is not valid JSON"));
        let layout = add("Raid night.json", Some(r#"{ "content": {} }"#)).unwrap();
        assert_eq!(layout.name, "Raid night");
    }
}
