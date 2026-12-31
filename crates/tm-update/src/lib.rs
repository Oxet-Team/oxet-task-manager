//! Finds a newer version of Oxet on GitHub, downloads and checks it, and
//! starts its installer. It never does anything by itself: Oxet asks for each
//! step. See ADR 0007.
#![cfg(windows)]

mod crypto;
mod http;
mod problem;
mod statement;
mod version;

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::BufWriter;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use serde::Deserialize;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{PCWSTR, w};

use crypto::{PublicKey, from_hex, sha256};
pub use problem::Problem;
pub use statement::Statement;
pub use version::Version;

/// The public half of the update key, as 128 hexadecimal digits. While the
/// file is empty, every update is refused.
const KEY: &str = include_str!("../update-key.txt");

const RELEASES: &str = "https://api.github.com/repos/Oxet-Team/oxet-task-manager/releases";
const DOWNLOADS: &str = "https://github.com/Oxet-Team/oxet-task-manager/releases/download";
/// The page of a version, for people.
const PAGES: &str = "https://github.com/Oxet-Team/oxet-task-manager/releases/tag";

const STATEMENT: &str = "update.json";
const SIGNATURE: &str = "update.json.sig";
const INSTALLER: &str = "setup.exe";
/// While it is not complete.
const PARTIAL: &str = "setup.exe.part";

/// `FILE_SHARE_READ`: others may read the file, but not change, replace or
/// delete it while it is open.
const ONLY_READ: u32 = 1;

/// A version that is newer than this one, with a correct signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub statement: Statement,
    /// The installer is on this PC and is the one that was signed.
    pub downloaded: bool,
}

/// An installer that was started. The file stays locked as long as this lives.
#[derive(Debug)]
pub struct Installing {
    child: Child,
    _file: File,
}

impl Installing {
    /// Wait for it. The installer closes Oxet, so this only returns if
    /// someone said no to Windows, or if something went wrong.
    pub fn wait(mut self) -> bool {
        self.child.wait().is_ok_and(|status| status.success())
    }
}

/// Which releases Oxet accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// Only finished releases (`0.3.11`).
    #[default]
    Stable,
    /// Beta test releases (`0.3.11-beta.1`) as well as finished releases.
    Beta,
}

impl Channel {
    /// Whether this channel accepts a version.
    pub fn accepts(self, version: Version) -> bool {
        match self {
            Self::Stable => !version.is_beta(),
            Self::Beta => true,
        }
    }
}

#[derive(Clone)]
pub struct Updates {
    releases: String,
    downloads: String,
    key: Option<PublicKey>,
    folder: PathBuf,
    current: Version,
    channel: Channel,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// The page that says what is new in a version.
pub fn page(version: Version) -> String {
    format!("{PAGES}/v{version}")
}

fn installer_name(version: Version) -> String {
    format!("OxetTaskManager-Setup-{version}-x64.exe")
}

/// The newest version in GitHub's list that is newer than this one and fits
/// `channel`. A release without a signature was made before updates existed,
/// or is not finished.
fn newest(list: &[u8], current: Version, channel: Channel) -> Result<Option<Version>, Problem> {
    let releases: Vec<Release> = serde_json::from_slice(list).map_err(|_| Problem::Answer)?;
    Ok(releases
        .iter()
        .filter(|release| !release.draft)
        .filter(|release| channel == Channel::Beta || !release.prerelease)
        .filter(|release| {
            let has = |name| release.assets.iter().any(|asset| asset.name == name);
            has(STATEMENT) && has(SIGNATURE)
        })
        .filter_map(|release| Version::from_tag(&release.tag_name))
        .filter(|version| channel.accepts(*version))
        .filter(|version| *version > current)
        .max())
}

impl Updates {
    /// `folder` belongs to updates alone: old files in it are deleted.
    pub fn new(folder: PathBuf, channel: Channel) -> Self {
        let updates = Self {
            releases: RELEASES.into(),
            downloads: DOWNLOADS.into(),
            key: from_hex(KEY.trim()),
            folder,
            current: Version::current(),
            channel,
        };
        #[cfg(debug_assertions)]
        let updates = updates.with_test_server();
        updates
    }

    pub fn set_channel(&mut self, channel: Channel) {
        self.channel = channel;
    }

    /// Only in builds for developers: take updates from a server on this PC.
    #[cfg(debug_assertions)]
    fn with_test_server(mut self) -> Self {
        if let Ok(server) = std::env::var("OXET_UPDATE_TEST_SERVER") {
            self.releases = format!("{server}/releases");
            self.downloads = format!("{server}/download");
            let key = std::env::var("OXET_UPDATE_TEST_KEY").unwrap_or_default();
            self.key = from_hex(key.trim());
        }
        self
    }

    fn place(&self, version: Version) -> PathBuf {
        self.folder.join(version.to_string())
    }

    fn read(&self, text: &[u8], signature: &[u8]) -> Result<Statement, Problem> {
        let key = self.key.as_ref().ok_or(Problem::Signature)?;
        Statement::read(text, signature, key)
    }

    /// Ask GitHub for a newer version. This sends one request, and two more
    /// if there is one.
    pub fn check(&self) -> Result<Option<Update>, Problem> {
        let mut list = Vec::new();
        let url = format!("{}?per_page=30", self.releases);
        http::get(&url, 4 * 1024 * 1024, &mut list)?;
        let Some(version) = newest(&list, self.current, self.channel)? else {
            self.keep_only(None);
            return Ok(None);
        };
        let get = |name: &str| {
            let mut file = Vec::new();
            let url = format!("{}/v{version}/{name}", self.downloads);
            http::get(&url, 4096, &mut file).map(|()| file)
        };
        let (text, signature) = (get(STATEMENT)?, get(SIGNATURE)?);
        let statement = self.read(&text, &signature)?;
        // A correct signature of some other version is not enough.
        if statement.version != version {
            return Err(Problem::Signature);
        }
        let place = self.place(version);
        fs::create_dir_all(&place)?;
        fs::write(place.join(STATEMENT), &text)?;
        fs::write(place.join(SIGNATURE), &signature)?;
        self.keep_only(Some(version));
        let downloaded = self.open_installer(&statement).is_ok();
        Ok(Some(Update {
            statement,
            downloaded,
        }))
    }

    /// What an earlier check found, without using the internet. It is checked
    /// again, because anything could have changed the files since.
    pub fn stored(&self) -> Option<Update> {
        let found = fs::read_dir(&self.folder)
            .ok()?
            .filter_map(|entry| Version::parse(entry.ok()?.file_name().to_str()?))
            .filter(|version| self.channel.accepts(*version) && *version > self.current)
            .max();
        self.keep_only(found);
        let place = self.place(found?);
        let text = fs::read(place.join(STATEMENT)).ok()?;
        let signature = fs::read(place.join(SIGNATURE)).ok()?;
        let statement = self.read(&text, &signature).ok()?;
        (Some(statement.version) == found).then(|| Update {
            downloaded: self.open_installer(&statement).is_ok(),
            statement,
        })
    }

    /// Get the installer, unless it is there already.
    pub fn download(&self, statement: &Statement) -> Result<(), Problem> {
        if self.open_installer(statement).is_ok() {
            return Ok(());
        }
        let version = statement.version;
        let place = self.place(version);
        fs::create_dir_all(&place)?;
        let partial = place.join(PARTIAL);
        let url = format!("{}/v{version}/{}", self.downloads, installer_name(version));
        let mut file = BufWriter::new(File::create(&partial)?);
        let result = http::get(&url, statement.size, &mut file)
            .and_then(|()| Ok(file.into_inner().map_err(|error| error.into_error())?))
            .and_then(|file| Ok(file.sync_all()?))
            .and_then(|()| Ok(fs::rename(&partial, place.join(INSTALLER))?));
        if let Err(problem) = result {
            let _ = fs::remove_file(&partial);
            return Err(match problem {
                // Longer than the installer that was signed.
                Problem::Answer => Problem::Damaged,
                other => other,
            });
        }
        self.open_or_delete(statement).map(|_| ())
    }

    /// The installer, locked and checked. The check and the start use the
    /// same lock, so no other program can swap the file in between.
    fn open_installer(&self, statement: &Statement) -> Result<File, Problem> {
        let path = self.place(statement.version).join(INSTALLER);
        let file = OpenOptions::new()
            .read(true)
            .share_mode(ONLY_READ)
            .open(path)?;
        if sha256(&file)? == (statement.sha256, statement.size) {
            Ok(file)
        } else {
            Err(Problem::Damaged)
        }
    }

    fn open_or_delete(&self, statement: &Statement) -> Result<File, Problem> {
        self.open_installer(statement).inspect_err(|problem| {
            if *problem == Problem::Damaged {
                let _ = fs::remove_file(self.place(statement.version).join(INSTALLER));
            }
        })
    }

    /// Start the installer. Windows then asks for an administrator, and after
    /// a yes the installer closes Oxet, replaces it and opens it again.
    pub fn install(&self, statement: &Statement) -> Result<Installing, Problem> {
        if statement.version <= self.current {
            return Err(Problem::Signature);
        }
        let file = self.open_or_delete(statement)?;
        let child = Command::new(self.place(statement.version).join(INSTALLER))
            // Only a window with the progress, without questions.
            .raw_arg("/SILENT /NORESTART /NOCANCEL /OXETUPDATE=1")
            .spawn()?;
        Ok(Installing { child, _file: file })
    }

    /// Delete the files of all other versions.
    fn keep_only(&self, version: Option<Version>) {
        let keep = version.map(|version| OsString::from(version.to_string()));
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let is_version = name.to_str().and_then(Version::parse).is_some();
            if is_version && Some(&name) != keep.as_ref() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Whether this program was put here by the installer. Anywhere else it is
/// the portable version, which the installer would not replace.
pub fn is_installed() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("OXET_UPDATE_TEST_INSTALLED").is_some() {
        return true;
    }
    let here = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_path_buf()));
    match (here, install_folder()) {
        (Some(here), Some(folder)) => same_folder(&here, &folder),
        _ => false,
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Where the installer put Oxet.
fn install_folder() -> Option<PathBuf> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: The names are NUL-terminated and `size` is the size of the
    // buffer in bytes. Windows makes sure that the text ends with a NUL.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{ABD68B01-7B2E-427B-A053-01DD0BF4452F}_is1"
            ),
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    // SAFETY: The buffer is NUL-terminated.
    let text = unsafe { PCWSTR(text.as_ptr()).to_string() }.ok()?;
    (!text.is_empty()).then(|| PathBuf::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::tests::TestKey;
    use crate::http::tests::Server;

    struct Setup {
        server: Server,
        key: TestKey,
        updates: Updates,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.updates.folder);
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    impl Setup {
        /// Version 1.0.0 on this PC, and nothing on the server.
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("oxet-update-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            let (server, key) = (Server::new(), TestKey::new());
            server.put("/releases?per_page=30", "[]");
            let updates = Updates {
                releases: format!("{}/releases", server.address),
                downloads: format!("{}/download", server.address),
                key: Some(key.public()),
                folder,
                current: version("1.0.0"),
                channel: Channel::Stable,
            };
            Self {
                server,
                key,
                updates,
            }
        }

        fn publish(&self, version: &str, installer: &[u8]) {
            self.publish_as(version, version, installer);
        }

        /// A release whose signed text can name another version.
        fn publish_as(&self, tag: &str, version: &str, installer: &[u8]) {
            let (hash, size) = sha256(installer).unwrap();
            let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
            let text = format!(r#"{{"version":"{version}","size":{size},"sha256":"{hash}"}}"#);
            let prerelease = tag.contains("-beta.");
            let list = format!(
                r#"[{{"tag_name":"v{tag}","prerelease":{prerelease},"draft":false,"assets":[{{"name":"update.json"}},{{"name":"update.json.sig"}}]}}]"#
            );
            let put = |name: &str, body: &[u8]| {
                self.server.put(&format!("/download/v{tag}/{name}"), body);
            };
            self.server.put("/releases?per_page=30", list);
            put(STATEMENT, text.as_bytes());
            put(SIGNATURE, &self.key.sign(text.as_bytes()));
            put(&format!("OxetTaskManager-Setup-{tag}-x64.exe"), installer);
        }

        fn requests(&self) -> usize {
            self.server.asked.lock().unwrap().len()
        }
    }

    #[test]
    fn the_newest_signed_version_is_picked() {
        let release = |tag: &str, draft: bool, prerelease: bool, signed: bool| {
            let assets = if signed {
                r#"[{"name":"update.json"},{"name":"update.json.sig"}]"#
            } else {
                r#"[{"name":"SHA256SUMS.txt"}]"#
            };
            format!(
                r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{prerelease},"assets":{assets}}}"#
            )
        };
        let pick = |releases: &[String], current: &str, channel: Channel| {
            let list = format!("[{}]", releases.join(","));
            newest(list.as_bytes(), version(current), channel).unwrap()
        };
        let old = release("v0.3.9", false, false, true);
        let same = release("v0.3.10", false, false, true);
        let beta1 = release("v0.3.11-beta.1", false, true, true);
        let beta2 = release("v0.3.11-beta.2", false, true, true);
        let next = release("v0.3.11", false, false, true);
        let next_beta = release("v0.3.12-beta.1", false, true, true);
        let last = release("v0.4.0", false, false, true);
        assert_eq!(pick(&[], "0.3.10", Channel::Stable), None);
        assert_eq!(
            pick(&[same.clone(), old.clone()], "0.3.10", Channel::Stable),
            None
        );
        assert_eq!(
            pick(&[old, next.clone(), last, same], "0.3.10", Channel::Stable),
            Some(version("0.4.0"))
        );
        // Stable ignores betas and prereleases; Beta picks them and graduates to Stable.
        assert_eq!(
            pick(&[beta1.clone(), beta2.clone()], "0.3.10", Channel::Stable),
            None
        );
        assert_eq!(
            pick(&[beta1.clone(), beta2.clone()], "0.3.10", Channel::Beta),
            Some(version("0.3.11-beta.2"))
        );
        assert_eq!(
            pick(
                &[beta1, beta2, next.clone()],
                "0.3.11-beta.1",
                Channel::Beta
            ),
            Some(version("0.3.11"))
        );
        assert_eq!(
            pick(
                &[next.clone(), next_beta.clone()],
                "0.3.11-beta.1",
                Channel::Stable
            ),
            Some(version("0.3.11"))
        );
        assert_eq!(
            pick(&[next.clone(), next_beta], "0.3.11", Channel::Beta),
            Some(version("0.3.12-beta.1"))
        );
        let draft = release("v0.5.0", true, false, true);
        let pre_plain = release("v0.5.1", false, true, true);
        let unsigned = release("v0.6.0", false, false, false);
        let odd = release("nightly", false, false, true);
        assert_eq!(
            pick(
                &[draft, pre_plain, unsigned, odd, next],
                "0.3.10",
                Channel::Stable
            ),
            Some(version("0.3.11"))
        );
        assert_eq!(
            newest(b"{}", version("0.3.10"), Channel::Stable),
            Err(Problem::Answer)
        );
    }

    #[test]
    fn switching_to_stable_drops_a_stored_beta() {
        let mut setup = Setup::new("channel");
        setup.updates.set_channel(Channel::Beta);
        setup.publish("1.0.1-beta.1", b"beta installer");
        let update = setup.updates.check().unwrap().unwrap();
        assert_eq!(update.statement.version, version("1.0.1-beta.1"));
        setup.updates.download(&update.statement).unwrap();
        assert!(setup.updates.stored().is_some());

        setup.updates.set_channel(Channel::Stable);
        assert_eq!(setup.updates.stored(), None);
        assert!(!setup.updates.folder.join("1.0.1-beta.1").exists());
    }

    #[test]
    fn an_update_is_found_downloaded_and_remembered() {
        let setup = Setup::new("whole");
        let updates = &setup.updates;
        assert_eq!(updates.check(), Ok(None));
        assert_eq!(setup.requests(), 1);
        setup.publish("1.0.1", b"installer");

        let update = updates.check().unwrap().unwrap();
        assert_eq!(update.statement.version, version("1.0.1"));
        assert!(!update.downloaded);
        assert_eq!(updates.stored(), Some(update.clone()));

        updates.download(&update.statement).unwrap();
        let file = updates.folder.join("1.0.1").join(INSTALLER);
        assert_eq!(fs::read(&file).unwrap(), b"installer");
        assert!(!file.with_file_name(PARTIAL).exists());
        let ready = Update {
            downloaded: true,
            ..update
        };
        assert_eq!(updates.check(), Ok(Some(ready.clone())));

        // Neither needs the internet again.
        let before = setup.requests();
        updates.download(&ready.statement).unwrap();
        assert_eq!(updates.stored(), Some(ready));
        assert_eq!(setup.requests(), before);

        // Once it is installed, nothing stays behind.
        let mut after = updates.clone();
        after.current = version("1.0.1");
        assert_eq!(after.stored(), None);
        assert!(!updates.folder.join("1.0.1").exists());
    }

    #[test]
    fn a_newer_version_replaces_the_waiting_one() {
        let setup = Setup::new("newer");
        setup.publish("1.0.1", b"first");
        let first = setup.updates.check().unwrap().unwrap();
        setup.updates.download(&first.statement).unwrap();
        setup.publish("1.0.2", b"second");
        let second = setup.updates.check().unwrap().unwrap();
        assert_eq!(second.statement.version, version("1.0.2"));
        assert!(!second.downloaded);
        assert!(!setup.updates.folder.join("1.0.1").exists());
    }

    #[test]
    fn a_wrong_signature_is_refused() {
        let setup = Setup::new("signature");
        setup.publish("1.0.1", b"installer");
        let sig = "/download/v1.0.1/update.json.sig";
        setup.server.put(sig, TestKey::new().sign(b"x"));
        assert_eq!(setup.updates.check(), Err(Problem::Signature));
        assert_eq!(setup.updates.stored(), None);

        // An old version with its own correct signature, offered as a new one.
        setup.publish_as("2.0.0", "0.9.0", b"old");
        assert_eq!(setup.updates.check(), Err(Problem::Signature));

        // Without a key in the program nothing is trusted.
        setup.publish("1.0.1", b"installer");
        let mut without = setup.updates.clone();
        without.key = None;
        assert_eq!(without.check(), Err(Problem::Signature));
    }

    #[test]
    fn a_changed_installer_is_refused_and_deleted() {
        let setup = Setup::new("changed");
        let updates = &setup.updates;
        setup.publish("1.0.1", b"installer");
        let update = updates.check().unwrap().unwrap();
        let url = "/download/v1.0.1/OxetTaskManager-Setup-1.0.1-x64.exe";
        // Same length, shorter and longer.
        for changed in ["Installer", "install", "installer and more"] {
            setup.server.put(url, changed);
            let result = updates.download(&update.statement);
            assert_eq!(result, Err(Problem::Damaged), "{changed}");
            let place = updates.folder.join("1.0.1");
            assert!(!place.join(INSTALLER).exists() && !place.join(PARTIAL).exists());
        }

        // Changed on this PC after it was checked.
        setup.server.put(url, "installer");
        updates.download(&update.statement).unwrap();
        fs::write(updates.folder.join("1.0.1").join(INSTALLER), "Installer").unwrap();
        assert!(!updates.stored().unwrap().downloaded);
        let started = updates.install(&update.statement);
        assert_eq!(started.unwrap_err(), Problem::Damaged);
        assert!(!updates.folder.join("1.0.1").join(INSTALLER).exists());
    }

    #[test]
    fn a_checked_installer_cannot_be_swapped() {
        let setup = Setup::new("locked");
        let updates = &setup.updates;
        setup.publish("1.0.1", b"installer");
        let update = updates.check().unwrap().unwrap();
        updates.download(&update.statement).unwrap();
        let place = updates.folder.join("1.0.1");
        let path = place.join(INSTALLER);
        let file = updates.open_installer(&update.statement).unwrap();
        assert!(fs::write(&path, "other").is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(fs::rename(&path, place.join("away.exe")).is_err());
        assert!(fs::rename(&place, updates.folder.join("away")).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"installer");
        drop(file);
        assert!(fs::write(&path, "other").is_ok());
    }

    /// The real start, with a program of Windows in place of the installer.
    #[test]
    fn the_installer_starts_while_it_is_locked() {
        let setup = Setup::new("start");
        let updates = &setup.updates;
        let windows = std::env::var("SystemRoot").unwrap();
        let program = Path::new(&windows).join(r"System32\where.exe");
        setup.publish("1.0.1", &fs::read(program).unwrap());
        let update = updates.check().unwrap().unwrap();
        updates.download(&update.statement).unwrap();
        // It does not know these options and says so.
        assert!(!updates.install(&update.statement).unwrap().wait());

        let mut newer = updates.clone();
        newer.current = version("1.0.1");
        assert!(newer.install(&update.statement).is_err());
    }

    #[test]
    fn a_failed_check_keeps_what_was_found() {
        let setup = Setup::new("offline");
        let mut updates = setup.updates.clone();
        setup.publish("1.0.1", b"installer");
        let update = updates.check().unwrap();
        updates.releases = format!("{}/missing", setup.server.address);
        assert_eq!(updates.check(), Err(Problem::Status(404)));
        assert_eq!(updates.stored(), update);
    }

    #[test]
    fn only_the_installed_folder_counts_as_installed() {
        assert!(!is_installed());
        let temp = std::env::temp_dir();
        assert!(same_folder(&temp, &temp.join(".")));
        assert!(!same_folder(&temp, &temp.join("missing")));
    }

    #[test]
    fn the_key_file_is_empty_or_a_key() {
        let key = KEY.trim();
        assert!(key.is_empty() || from_hex::<64>(key).is_some());
    }
}
