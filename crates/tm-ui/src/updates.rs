//! New versions of Oxet: when to look for one, the message about it, and the
//! choice in Settings.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px};
use tm_update::{Channel, Problem, Update, Updates, Version, is_installed, page};

use crate::theme::rgb;
use crate::{
    DIM, SpikeApp, TEXT, View, accent_button, flat_action_button, flat_button, outside,
    settings_row,
};

/// Opening Oxet should not have to wait for this.
const FIRST_LOOK: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_secs(60 * 60);
const DAY: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum UpdateMode {
    /// Download new versions, then ask.
    #[default]
    Automatic,
    /// Download nothing until someone says so.
    Tell,
    Off,
}

impl UpdateMode {
    const ALL: [Self; 3] = [Self::Automatic, Self::Tell, Self::Off];

    pub(crate) fn from_pref(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.pref_value() == value)
            .unwrap_or_default()
    }

    pub(crate) fn pref_value(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Tell => "tell",
            Self::Off => "off",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Tell => "Tell me",
            Self::Off => "Off",
        }
    }
}

const CHANNELS: [Channel; 2] = [Channel::Stable, Channel::Beta];

pub(crate) fn channel_from_pref(value: &str) -> Channel {
    channel_for(value, Version::current())
}

fn channel_for(value: &str, current: Version) -> Channel {
    match value {
        "stable" => Channel::Stable,
        "beta" => Channel::Beta,
        _ if current.is_beta() => Channel::Beta,
        _ => Channel::Stable,
    }
}

fn channel_pref_value(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "stable",
        Channel::Beta => "beta",
    }
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "Stable",
        Channel::Beta => "Beta",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Looking,
    Downloading,
    Installing,
}

pub(crate) struct UpdateState {
    updates: Updates,
    /// The portable version cannot replace itself.
    installed: bool,
    found: Option<Update>,
    busy: Option<Busy>,
    /// Someone clicked Later. Counts until Oxet is opened again.
    later: bool,
    /// What an earlier start of Oxet found was read.
    remembered: bool,
    /// How the last look or download ended, for Settings.
    outcome: Option<Result<(), Problem>>,
}

impl UpdateState {
    pub(crate) fn new(channel: Channel) -> Self {
        Self {
            updates: Updates::new(outside::folder().join("updates"), channel),
            installed: is_installed(),
            found: None,
            busy: None,
            later: false,
            remembered: false,
            outcome: None,
        }
    }

    /// Oxet gets the installer without a click.
    fn downloads(&self, mode: UpdateMode) -> bool {
        self.installed && mode == UpdateMode::Automatic
    }

    /// What to download by itself now.
    fn wants_download(&self, mode: UpdateMode, skipped: Option<&str>) -> bool {
        self.downloads(mode)
            && self.found.as_ref().is_some_and(|update| {
                !update.downloaded && !is_skipped(update.statement.version, skipped)
            })
    }

    /// The update to show a message about.
    fn to_show(&self, mode: UpdateMode, skipped: Option<&str>) -> Option<&Update> {
        let update = self.found.as_ref()?;
        let shown = mode != UpdateMode::Off
            && !self.later
            && self.busy.is_none()
            && !is_skipped(update.statement.version, skipped)
            && (update.downloaded || !self.downloads(mode));
        shown.then_some(update)
    }

    /// The line in Settings.
    fn status(&self, skipped: Option<&str>) -> String {
        let new = self.found.as_ref().map(|update| update.statement.version);
        match (self.busy, new) {
            (Some(Busy::Looking), _) => return "Looking for a new version…".into(),
            (Some(Busy::Downloading), Some(new)) => return format!("Downloading version {new}…"),
            (Some(Busy::Installing), Some(new)) => return format!("Installing version {new}…"),
            _ => {}
        }
        let current = Version::current();
        match (&self.outcome, new) {
            (Some(Err(problem)), _) => problem.to_string(),
            (_, Some(new)) if is_skipped(new, skipped) => {
                format!("You have version {current}. You skipped version {new}.")
            }
            (_, Some(new)) => format!("You have version {current}. Version {new} is available."),
            (Some(Ok(())), None) => format!("Version {current} is the newest."),
            (None, None) => format!("You have version {current}."),
        }
    }
}

fn is_skipped(version: Version, skipped: Option<&str>) -> bool {
    skipped == Some(version.to_string().as_str())
}

/// Once a day. A clock that was set back does not stop the checks.
fn is_due(now: u64, last: Option<u64>) -> bool {
    last.is_none_or(|last| now < last || now - last >= DAY)
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// Title and text of the message.
fn message(update: &Update, installed: bool) -> (String, &'static str) {
    let version = update.statement.version;
    if !installed {
        return (
            format!("Oxet {version} is available"),
            "This is the portable version. Download the new one and replace the files.",
        );
    }
    let title = if update.downloaded {
        format!("Oxet {version} is ready")
    } else {
        format!("Oxet {version} is available")
    };
    (
        title,
        "Windows asks for an administrator. Then Oxet closes and opens again as the new version.",
    )
}

impl SpikeApp {
    pub(crate) fn update_mode(&self) -> UpdateMode {
        UpdateMode::from_pref(&self.preferences.updates)
    }

    pub(crate) fn update_channel(&self) -> Channel {
        channel_from_pref(&self.preferences.update_channel)
    }

    /// Look for updates as long as Oxet is open.
    pub(crate) fn watch_updates(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut wait = FIRST_LOOK;
            loop {
                cx.background_executor().timer(wait).await;
                if this.update(cx, |this, cx| this.update_tick(cx)).is_err() {
                    break;
                }
                wait = TICK;
            }
        })
        .detach();
    }

    fn update_tick(&mut self, cx: &mut Context<Self>) {
        let mode = self.update_mode();
        if mode == UpdateMode::Off || self.updates.busy.is_some() {
            return;
        }
        if !self.updates.remembered {
            self.updates.remembered = true;
            let look = |updates: &Updates| updates.stored();
            self.update_job(Busy::Looking, look, cx, |this, found, cx| {
                this.updates.found = found;
                this.update_tick(cx);
            });
        } else if is_due(seconds_now(), self.preferences.update_checked) {
            self.look_for_update(false, cx);
        } else if self
            .updates
            .wants_download(mode, self.preferences.update_skipped.as_deref())
        {
            self.download_update(false, cx);
        }
    }

    /// Do the slow part on its own thread, then go on here.
    fn update_job<T: Send + 'static>(
        &mut self,
        busy: Busy,
        job: impl FnOnce(&Updates) -> T + Send + 'static,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.updates.busy = Some(busy);
        let (sender, receiver) = flume::bounded(1);
        let updates = self.updates.updates.clone();
        let started = std::thread::Builder::new()
            .name("tm-updates".into())
            .spawn(move || sender.send(job(&updates)).ok());
        if started.is_err() {
            self.updates.busy = None;
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = receiver.recv_async().await;
            let _ = this.update(cx, |this, cx| {
                this.updates.busy = None;
                if let Ok(result) = result {
                    done(this, result, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `asked` when someone clicked, so they get an answer in any case.
    fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        if self.updates.busy.is_some() {
            return;
        }
        if asked {
            self.updates.later = false;
            self.preferences.update_skipped = None;
        }
        let channel = self.update_channel();
        let look = |updates: &Updates| updates.check();
        self.update_job(Busy::Looking, look, cx, move |this, result, cx| {
            if this.update_channel() != channel {
                return;
            }
            match result {
                Ok(found) => {
                    this.updates.outcome = Some(Ok(()));
                    this.updates.found = found;
                    this.preferences.update_checked = Some(seconds_now());
                    this.persist_preferences(cx);
                }
                Err(problem) => {
                    this.updates.outcome = Some(Err(problem));
                    return;
                }
            }
            let skipped = this.preferences.update_skipped.as_deref();
            if this.updates.wants_download(this.update_mode(), skipped) {
                this.download_update(false, cx);
            }
        });
    }

    fn download_update(&mut self, then_install: bool, cx: &mut Context<Self>) {
        let Some(update) = &self.updates.found else {
            return;
        };
        let statement = update.statement.clone();
        let get = move |updates: &Updates| updates.download(&statement);
        self.update_job(Busy::Downloading, get, cx, move |this, result, cx| {
            if result.is_ok()
                && let Some(update) = &mut this.updates.found
            {
                update.downloaded = true;
                if then_install {
                    this.install_update(cx);
                }
            } else if let Err(problem) = &result
                && then_install
            {
                this.show_notice(false, &problem.to_string(), cx);
            }
            this.updates.outcome = Some(result);
        });
    }

    /// Someone clicked Update.
    fn start_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = &self.updates.found else {
            return;
        };
        if self.updates.busy.is_some() {
            return;
        }
        if !self.updates.installed {
            cx.open_url(&page(update.statement.version));
            self.updates.later = true;
            cx.notify();
        } else if update.downloaded {
            self.install_update(cx);
        } else {
            self.download_update(true, cx);
        }
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = &self.updates.found else {
            return;
        };
        let statement = update.statement.clone();
        // The installer closes Oxet.
        let _ = self.save_now();
        let install = move |updates: &Updates| Ok(updates.install(&statement)?.wait());
        self.update_job(Busy::Installing, install, cx, |this, result, cx| {
            let current = Version::current();
            let (ok, text) = match result {
                Ok(true) => (
                    true,
                    "The update is installed. Close Oxet and open it again.".into(),
                ),
                Ok(false) => (
                    false,
                    format!("Oxet was not updated. You still have version {current}."),
                ),
                Err(Problem::Damaged) => {
                    // The next try downloads it again.
                    if let Some(update) = &mut this.updates.found {
                        update.downloaded = false;
                    }
                    (false, Problem::Damaged.to_string())
                }
                Err(problem) => (false, problem.to_string()),
            };
            this.show_notice(ok, &text, cx);
        });
    }

    fn set_update_mode(&mut self, mode: UpdateMode, cx: &mut Context<Self>) {
        if self.update_mode() == mode {
            return;
        }
        self.preferences.updates = mode.pref_value().to_string();
        self.updates.later = false;
        self.persist_preferences(cx);
        self.update_tick(cx);
        cx.notify();
    }

    fn set_update_channel(&mut self, channel: Channel, cx: &mut Context<Self>) {
        if self.update_channel() == channel {
            return;
        }
        self.preferences.update_channel = channel_pref_value(channel).to_string();
        self.updates.updates.set_channel(channel);
        self.updates.later = false;
        self.updates.outcome = None;
        if self
            .updates
            .found
            .as_ref()
            .is_some_and(|update| !channel.accepts(update.statement.version))
        {
            self.updates.found = None;
        }
        self.persist_preferences(cx);
        if self.update_mode() != UpdateMode::Off && self.updates.busy.is_none() {
            self.look_for_update(false, cx);
        }
        cx.notify();
    }

    fn skip_update(&mut self, cx: &mut Context<Self>) {
        if let Some(update) = &self.updates.found {
            self.preferences.update_skipped = Some(update.statement.version.to_string());
            self.persist_preferences(cx);
            cx.notify();
        }
    }
}

/// The message in the corner. It stays until someone answers.
pub(crate) fn update_message(
    app: &SpikeApp,
    inset: (f32, f32),
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    // A notice has the same place, but only for a few seconds. Settings has
    // the same buttons, and the message would cover some of them.
    if app.notice.is_some() || app.customizing() || app.view == View::Settings {
        return None;
    }
    let skipped = app.preferences.update_skipped.as_deref();
    let update = app.updates.to_show(app.update_mode(), skipped)?;
    let installed = app.updates.installed;
    let version = update.statement.version;
    let (title, text) = message(update, installed);
    let buttons = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_end()
        .gap_2()
        .child(flat_action_button(
            "update-news",
            "What's new",
            true,
            cx.listener(move |_, _, _, cx| cx.open_url(&page(version))),
        ))
        .child(flat_action_button(
            "update-skip",
            "Skip this version",
            true,
            cx.listener(|this, _, _, cx| this.skip_update(cx)),
        ))
        .child(flat_action_button(
            "update-later",
            "Later",
            true,
            cx.listener(|this, _, _, cx| {
                this.updates.later = true;
                cx.notify();
            }),
        ))
        .child(accent_button(
            "update-now",
            if installed { "Update" } else { "Download" },
            cx.listener(|this, _, _, cx| this.start_update(cx)),
        ));
    Some(
        div()
            .id("update-message")
            .absolute()
            .right(px(16.0 + inset.0))
            .bottom(px(16.0 + inset.1))
            .w(px(440.0))
            .occlude()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(0x3f6f9f))
            .bg(rgb(0x262626))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(title),
            )
            .child(div().text_xs().text_color(rgb(DIM)).child(text))
            .child(buttons)
            .into_any_element(),
    )
}

/// Rows for Settings > Updates.
pub(crate) fn update_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let state = &app.updates;
    let mut modes = div().flex().flex_row().gap_1();
    for mode in UpdateMode::ALL {
        modes = modes.child(flat_button(
            match mode {
                UpdateMode::Automatic => "settings-updates-automatic",
                UpdateMode::Tell => "settings-updates-tell",
                UpdateMode::Off => "settings-updates-off",
            },
            mode.label(),
            app.update_mode() == mode,
            cx.listener(move |this, _, _, cx| this.set_update_mode(mode, cx)),
        ));
    }
    let text = if state.installed {
        "Asks GitHub once a day while Oxet is open. Automatic downloads a new version and asks before it installs. Tell me downloads nothing until you say so. With Off, Oxet never contacts GitHub by itself."
    } else {
        "Asks GitHub once a day while Oxet is open. This is the portable version, so it only shows a message with a link. With Off, Oxet never contacts GitHub by itself."
    };
    let free = state.busy.is_none();
    let mut buttons = div().flex().flex_row().gap_1();
    if state.found.is_some() {
        buttons = buttons.child(flat_action_button(
            "settings-update-now",
            if state.installed {
                "Update"
            } else {
                "Download"
            },
            free,
            cx.listener(|this, _, _, cx| this.start_update(cx)),
        ));
    }
    let buttons = buttons.child(flat_action_button(
        "settings-update-check",
        "Check now",
        free,
        cx.listener(|this, _, _, cx| this.look_for_update(true, cx)),
    ));
    let mut channels = div().flex().flex_row().gap_1();
    let current_channel = app.update_channel();
    for channel in CHANNELS {
        channels = channels.child(flat_button(
            match channel {
                Channel::Stable => "settings-updates-channel-stable",
                Channel::Beta => "settings-updates-channel-beta",
            },
            channel_label(channel),
            current_channel == channel,
            cx.listener(move |this, _, _, cx| this.set_update_channel(channel, cx)),
        ));
    }
    let channel_text = if current_channel == Channel::Stable && Version::current().is_beta() {
        "You are on a beta version. Oxet will move back to Stable with the next finished release."
    } else {
        "Stable only installs finished releases. Beta also offers test versions early, and moves onto Stable when the finished version comes out."
    };
    let status = state.status(app.preferences.update_skipped.as_deref());
    vec![
        settings_row("New versions", text, modes.into_any_element()),
        settings_row("Update channel", channel_text, channels.into_any_element()),
        settings_row("Check for updates", &status, buttons.into_any_element()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(installed: bool, downloaded: Option<bool>) -> UpdateState {
        let mut state = UpdateState::new(Channel::Stable);
        state.installed = installed;
        state.found = downloaded.map(update);
        state
    }

    fn update(downloaded: bool) -> Update {
        Update {
            statement: tm_update::Statement::for_tests("9.8.7"),
            downloaded,
        }
    }

    #[test]
    fn modes_survive_saving() {
        for mode in UpdateMode::ALL {
            assert_eq!(UpdateMode::from_pref(mode.pref_value()), mode);
        }
        assert_eq!(UpdateMode::from_pref("?"), UpdateMode::Automatic);
    }

    #[test]
    fn channel_follows_saved_choice_or_running_version() {
        let stable = Version::parse("0.3.11").unwrap();
        let beta = Version::parse("0.3.11-beta.1").unwrap();
        assert_eq!(channel_for("", stable), Channel::Stable);
        assert_eq!(channel_for("", beta), Channel::Beta);
        assert_eq!(channel_for("beta", stable), Channel::Beta);
        assert_eq!(channel_for("stable", beta), Channel::Stable);
        for channel in CHANNELS {
            assert_eq!(channel_for(channel_pref_value(channel), stable), channel);
            assert_eq!(channel_for(channel_pref_value(channel), beta), channel);
        }
    }

    #[test]
    fn github_is_asked_once_a_day() {
        assert!(is_due(1_000_000, None));
        assert!(!is_due(1_000_000, Some(1_000_000)));
        assert!(!is_due(1_000_000 + DAY - 1, Some(1_000_000)));
        assert!(is_due(1_000_000 + DAY, Some(1_000_000)));
        // The clock was wrong when it was asked.
        assert!(is_due(1_000_000, Some(9_000_000)));
    }

    #[test]
    fn only_automatic_and_installed_downloads_by_itself() {
        use UpdateMode::{Automatic, Off, Tell};
        let new = state(true, Some(false));
        assert!(new.wants_download(Automatic, None));
        assert!(!new.wants_download(Tell, None));
        assert!(!new.wants_download(Off, None));
        assert!(!new.wants_download(Automatic, Some("9.8.7")));
        assert!(new.wants_download(Automatic, Some("9.8.6")));
        assert!(!state(true, Some(true)).wants_download(Automatic, None));
        assert!(!state(true, None).wants_download(Automatic, None));
        assert!(!state(false, Some(false)).wants_download(Automatic, None));
    }

    #[test]
    fn the_message_waits_for_the_download_and_stays_away_when_told() {
        use UpdateMode::{Automatic, Off, Tell};
        let shown = |state: &UpdateState, mode, skipped| state.to_show(mode, skipped).is_some();
        let (new, mut ready) = (state(true, Some(false)), state(true, Some(true)));
        assert!(!shown(&new, Automatic, None));
        assert!(shown(&new, Tell, None));
        assert!(shown(&ready, Automatic, None));
        assert!(shown(&state(false, Some(false)), Automatic, None));
        assert!(!shown(&ready, Off, None));
        assert!(!shown(&ready, Automatic, Some("9.8.7")));
        assert!(shown(&ready, Automatic, Some("9.8.6")));
        ready.busy = Some(Busy::Installing);
        assert!(!shown(&ready, Automatic, None));
        ready.busy = None;
        ready.later = true;
        assert!(!shown(&ready, Automatic, None));
    }

    #[test]
    fn settings_says_what_is_going_on() {
        let mut now = state(true, None);
        assert!(now.status(None).starts_with("You have version"));
        now.busy = Some(Busy::Looking);
        assert!(now.status(None).starts_with("Looking"));
        now.busy = None;
        now.outcome = Some(Ok(()));
        assert!(now.status(None).ends_with("is the newest."));
        now.outcome = Some(Err(Problem::Offline(12007)));
        assert!(now.status(None).contains("internet connection"));
        now.outcome = Some(Ok(()));
        now.found = Some(update(false));
        assert!(now.status(None).ends_with("Version 9.8.7 is available."));
        assert!(
            now.status(Some("9.8.7"))
                .ends_with("You skipped version 9.8.7.")
        );
        now.busy = Some(Busy::Downloading);
        assert_eq!(now.status(None), "Downloading version 9.8.7…");
    }

    #[test]
    fn the_message_fits_the_way_oxet_was_set_up() {
        assert_eq!(message(&update(true), true).0, "Oxet 9.8.7 is ready");
        assert_eq!(message(&update(false), true).0, "Oxet 9.8.7 is available");
        let (title, text) = message(&update(false), false);
        assert_eq!(title, "Oxet 9.8.7 is available");
        assert!(text.contains("portable") && !text.contains("administrator"));
    }
}
