//! Commands people add to the menus and toolbars themselves.
//!
//! Programs choose their own names and paths, so those are only ever filled
//! into arguments that were already split, and quoted afterwards. Nothing here
//! starts anything.

use std::fmt;

use crate::command::ProcessTarget;

pub const MAX_COMMAND_NAME: usize = 30;
const MAX_TEXT: usize = 2000;
const PLACEHOLDERS: [&str; 4] = ["{pid}", "{name}", "{path}", "{folder}"];
/// Programs that read their options as commands, like batch files do.
const SHELLS: [&str; 10] = [
    "cmd",
    "powershell",
    "pwsh",
    "bash",
    "sh",
    "wsl",
    "wt",
    "wscript",
    "cscript",
    "mshta",
];

/// Whether the person has agreed to a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approval {
    Approved,
    /// Suggested by a tool. `replaces` is the command it would change.
    Waiting {
        from: String,
        replaces: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCommand {
    pub id: String,
    pub name: String,
    /// Full path of the program.
    pub program: String,
    pub options: String,
    /// Folder to start in. Empty for the program's own.
    pub folder: String,
    /// Ask before running.
    pub ask: bool,
    pub admin: bool,
    pub approval: Approval,
}

/// The process a command is used on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTarget {
    pub process: ProcessTarget,
    pub path: Option<String>,
}

/// Exactly what will be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub program: String,
    pub arguments: Vec<String>,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    EmptyName,
    NameTooLong,
    NoProgram,
    ProgramPath,
    FolderPath,
    TooLong,
    Characters,
    OpenQuote,
    /// A shell or batch file, with a value a program can choose.
    ShellValue(String),
    NoProcess,
    NoPath(String),
    /// The process has a name that a program could take for an option.
    OptionName(String),
    Waiting,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => f.write_str("Enter a name."),
            Self::NameTooLong => f.write_str("Use 30 characters or fewer for the name."),
            Self::NoProgram => f.write_str("Choose a program to run."),
            Self::ProgramPath => f.write_str("Oxet can't find that program. Use its full path."),
            Self::FolderPath => f.write_str("Use the full path of the start folder."),
            Self::TooLong => f.write_str("That is too long. Use 2,000 characters or fewer."),
            Self::Characters => f.write_str("That contains characters Windows cannot use here."),
            Self::OpenQuote => f.write_str(
                "A quote is left open. If a quoted part ends in \\, write \\\\ instead.",
            ),
            Self::ShellValue(program) => write!(
                f,
                "{program} reads its options as commands, so it can only use {{pid}}. A program could pick a name that it would run."
            ),
            Self::NoProcess => f.write_str("Select a process first."),
            Self::NoPath(name) => write!(f, "Windows does not say where {name} is."),
            Self::OptionName(name) => write!(
                f,
                "{name} starts like an option, so the program could misread it. The command was not run."
            ),
            Self::Waiting => f.write_str("This command is still waiting for your OK."),
        }
    }
}

impl std::error::Error for CommandError {}

/// Last part of a path. Windows accepts both slashes, and ignores dots and
/// spaces at the end.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .trim_end_matches(['.', ' '])
}

fn is_batch(program: &str) -> bool {
    let name = file_name(program).to_ascii_lowercase();
    name.ends_with(".bat") || name.ends_with(".cmd")
}

fn reads_commands(program: &str) -> bool {
    let name = file_name(program).to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    is_batch(program) || SHELLS.contains(&stem)
}

fn is_full_path(path: &str) -> bool {
    let mut start = path.chars();
    let drive = start.next().is_some_and(|c| c.is_ascii_alphabetic())
        && start.next() == Some(':')
        && matches!(start.next(), Some('\\' | '/'));
    let shared = path.starts_with(r"\\") && !path.starts_with(r"\\.\");
    drive || shared
}

/// Folder of a file, as `C:\` for one at the top of a drive.
fn folder_of(path: &str) -> &str {
    let end = path.rfind(['\\', '/']).unwrap_or(0);
    let folder = &path[..end];
    if folder.ends_with(':') {
        &path[..=end]
    } else {
        folder
    }
}

/// Split options the way Windows programs do: at spaces outside quotes, with
/// `\"` for a quote.
fn split_options(options: &str) -> Result<Vec<String>, CommandError> {
    let mut arguments = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    let mut chars = options.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    slashes += 1;
                }
                let text = current.get_or_insert_default();
                if chars.peek() == Some(&'"') {
                    text.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        text.push('"');
                    }
                } else {
                    text.extend(std::iter::repeat_n('\\', slashes));
                }
            }
            '"' => {
                let text = current.get_or_insert_default();
                if quoted && chars.next_if_eq(&'"').is_some() {
                    text.push('"');
                } else {
                    quoted = !quoted;
                }
            }
            ' ' | '\t' if !quoted => arguments.extend(current.take()),
            _ => current.get_or_insert_default().push(c),
        }
    }
    if quoted {
        return Err(CommandError::OpenQuote);
    }
    arguments.extend(current);
    Ok(arguments)
}

/// Quote one argument so that Windows programs read back the same text.
fn push_quoted(line: &mut String, argument: &str) {
    let plain = !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\u{b}', '"']);
    if plain {
        line.push_str(argument);
        return;
    }
    line.push('"');
    let mut slashes = 0;
    for c in argument.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        // Backslashes only need doubling in front of a quote.
        let count = if c == '"' { slashes * 2 + 1 } else { slashes };
        line.extend(std::iter::repeat_n('\\', count));
        slashes = 0;
        line.push(c);
    }
    line.extend(std::iter::repeat_n('\\', slashes * 2));
    line.push('"');
}

impl OwnCommand {
    /// Whether this can be saved, whatever process it is used on.
    pub fn check(&self) -> Result<(), CommandError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(CommandError::EmptyName);
        }
        if name.chars().count() > MAX_COMMAND_NAME {
            return Err(CommandError::NameTooLong);
        }
        let texts = [&self.name, &self.program, &self.options, &self.folder];
        if texts.iter().any(|text| text.chars().any(char::is_control)) {
            return Err(CommandError::Characters);
        }
        if texts.iter().any(|text| text.chars().count() > MAX_TEXT) {
            return Err(CommandError::TooLong);
        }
        if self.program.trim().is_empty() {
            return Err(CommandError::NoProgram);
        }
        if !is_full_path(&self.program) || file_name(&self.program).is_empty() {
            return Err(CommandError::ProgramPath);
        }
        if self.program.contains('"') || self.folder.contains('"') {
            return Err(CommandError::Characters);
        }
        if !self.folder.is_empty() && !is_full_path(&self.folder) {
            return Err(CommandError::FolderPath);
        }
        split_options(&self.options)?;
        let chosen_by_programs = ["{name}", "{path}", "{folder}"];
        if reads_commands(&self.program)
            && chosen_by_programs
                .iter()
                .any(|value| self.options.contains(value))
        {
            let program = file_name(&self.program).to_string();
            return Err(CommandError::ShellValue(program));
        }
        Ok(())
    }

    /// Whether it uses something of the selected process.
    pub fn needs_process(&self) -> bool {
        PLACEHOLDERS
            .iter()
            .any(|value| self.options.contains(value))
    }

    /// Fill in the process. Fails for a command that is not approved.
    pub fn prepare(&self, target: Option<&CommandTarget>) -> Result<Prepared, CommandError> {
        if self.approval != Approval::Approved {
            return Err(CommandError::Waiting);
        }
        self.preview(target)
    }

    /// Like [`Self::prepare`], also for a command that is still waiting. Only
    /// to show it.
    pub fn preview(&self, target: Option<&CommandTarget>) -> Result<Prepared, CommandError> {
        self.check()?;
        let arguments = split_options(&self.options)?
            .iter()
            .map(|argument| fill(argument, target))
            .collect::<Result<_, _>>()?;
        let folder = if self.folder.is_empty() {
            folder_of(&self.program)
        } else {
            &self.folder
        };
        Ok(Prepared {
            program: self.program.clone(),
            arguments,
            folder: (!folder.is_empty()).then(|| folder.to_string()),
        })
    }
}

/// Replace the values in one argument, in a single pass, so that a value which
/// itself looks like `{path}` stays as it is.
fn fill(argument: &str, target: Option<&CommandTarget>) -> Result<String, CommandError> {
    let mut filled = String::new();
    let mut rest = argument;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(value) = PLACEHOLDERS.iter().find(|value| rest.starts_with(**value)) else {
            filled.push('{');
            rest = &rest[1..];
            continue;
        };
        let target = target.ok_or(CommandError::NoProcess)?;
        let name = &target.process.name;
        let path = || {
            target
                .path
                .as_deref()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| CommandError::NoPath(name.clone()))
        };
        match *value {
            "{pid}" => filled.push_str(&target.process.key.pid.to_string()),
            "{name}" => {
                if filled.is_empty() && name.starts_with(['-', '/']) {
                    return Err(CommandError::OptionName(name.clone()));
                }
                filled.push_str(name);
            }
            "{path}" => filled.push_str(path()?),
            _ => filled.push_str(folder_of(path()?)),
        }
        rest = &rest[value.len()..];
    }
    filled.push_str(rest);
    if filled.contains('\0') {
        return Err(CommandError::Characters);
    }
    Ok(filled)
}

impl Prepared {
    /// Batch files are read by `cmd.exe`, not started themselves.
    pub fn is_batch(&self) -> bool {
        is_batch(&self.program)
    }

    /// The options as one text, quoted where needed.
    pub fn parameters(&self) -> String {
        let mut line = String::new();
        for argument in &self.arguments {
            if !line.is_empty() {
                line.push(' ');
            }
            push_quoted(&mut line, argument);
        }
        line
    }

    /// The whole command as Windows gets it, and as people see it.
    pub fn command_line(&self) -> String {
        format!("\"{}\" {}", self.program, self.parameters())
            .trim_end()
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessKey;

    fn command(program: &str, options: &str) -> OwnCommand {
        OwnCommand {
            id: "a1".to_string(),
            name: "Open".to_string(),
            program: program.to_string(),
            options: options.to_string(),
            folder: String::new(),
            ask: false,
            admin: false,
            approval: Approval::Approved,
        }
    }

    fn target(name: &str, path: Option<&str>) -> CommandTarget {
        CommandTarget {
            process: ProcessTarget {
                key: ProcessKey {
                    pid: 4412,
                    start_time_100ns: 7,
                },
                name: name.to_string(),
                efficiency_mode: false,
            },
            path: path.map(str::to_string),
        }
    }

    fn arguments(options: &str, target: &CommandTarget) -> Result<Vec<String>, CommandError> {
        command(r"C:\Tools\tool.exe", options)
            .prepare(Some(target))
            .map(|prepared| prepared.arguments)
    }

    #[test]
    fn names_have_1_to_30_characters() {
        let named = |name: &str| {
            let mut command = command(r"C:\a.exe", "");
            command.name = name.to_string();
            command.check()
        };
        assert_eq!(named("  "), Err(CommandError::EmptyName));
        assert_eq!(named(&"ü".repeat(30)), Ok(()));
        assert_eq!(named(&"a".repeat(31)), Err(CommandError::NameTooLong));
        assert_eq!(named("two\nlines"), Err(CommandError::Characters));
    }

    #[test]
    fn a_program_needs_a_full_path() {
        let check = |program: &str| command(program, "").check();
        assert_eq!(check(""), Err(CommandError::NoProgram));
        for program in [
            "notepad",
            r"tool\a.exe",
            r"\a.exe",
            "C:a.exe",
            r"\\.\pipe\a",
        ] {
            assert_eq!(check(program), Err(CommandError::ProgramPath), "{program}");
        }
        for program in [r"C:\a.exe", "D:/b/c.exe", r"\\server\share\a.exe"] {
            assert_eq!(check(program), Ok(()), "{program}");
        }
        assert_eq!(check("C:\\a\".exe"), Err(CommandError::Characters));
        let mut elsewhere = command(r"C:\a.exe", "");
        elsewhere.folder = "sub".to_string();
        assert_eq!(elsewhere.check(), Err(CommandError::FolderPath));
    }

    #[test]
    fn options_split_at_spaces_outside_quotes() {
        let split = |options: &str| split_options(options).unwrap();
        assert_eq!(split("  -a   b "), ["-a", "b"]);
        assert_eq!(split(r#"--in "a b" c"#), ["--in", "a b", "c"]);
        assert_eq!(split(r#"--in="a b" """#), ["--in=a b", ""]);
        assert_eq!(
            split(r#"C:\a\b "C:\a b\\" \"x\""#),
            [r"C:\a\b", r"C:\a b\", "\"x\""]
        );
        assert!(split("").is_empty());
    }

    #[test]
    fn an_open_quote_is_refused() {
        for options in [r#"--in "a b"#, r#""{folder}\""#] {
            let error = command(r"C:\a.exe", options).check();
            assert_eq!(error, Err(CommandError::OpenQuote), "{options}");
        }
    }

    #[test]
    fn values_fill_in_after_splitting() {
        let process = target("demo app.exe", Some(r"C:\My Apps\demo app.exe"));
        assert_eq!(
            arguments(r#"--in "{path}" --id={pid} {folder} {name}"#, &process).unwrap(),
            [
                "--in",
                r"C:\My Apps\demo app.exe",
                "--id=4412",
                r"C:\My Apps",
                "demo app.exe"
            ]
        );
        let top = target("a.exe", Some(r"C:\a.exe"));
        assert_eq!(arguments("{folder}", &top).unwrap(), [r"C:\"]);
    }

    #[test]
    fn a_hostile_name_stays_one_value() {
        for name in [
            r#"a" & calc & ".exe"#,
            "$(calc).exe",
            "a --delete everything.exe",
            "{path}.exe",
        ] {
            let process = target(name, Some(r"C:\a.exe"));
            assert_eq!(arguments("x {name} y", &process).unwrap(), ["x", name, "y"]);
        }
    }

    #[test]
    fn other_braces_are_left_alone() {
        let process = target("a.exe", None);
        assert_eq!(
            arguments("/x {1234-AB} {PID} {", &process).unwrap(),
            ["/x", "{1234-AB}", "{PID}", "{"]
        );
    }

    #[test]
    fn shells_and_batch_files_only_take_the_pid() {
        let programs = [
            r"C:\Windows\System32\cmd.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.EXE",
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\Program Files\Git\bin\bash.exe",
            "C:/Program Files/Git/bin/sh.exe",
            r"C:\Windows\System32\wsl.exe",
            r"C:\Apps\wt.exe",
            r"C:\Windows\System32\wscript.exe",
            r"C:\Windows\System32\cscript.exe",
            r"C:\Windows\System32\mshta.exe",
            r"C:\Tools\run.bat",
            r"C:\Tools\RUN.Cmd",
            r"C:\Tools\run.bat. .",
        ];
        for program in programs {
            assert_eq!(command(program, "-x {pid}").check(), Ok(()), "{program}");
            for value in ["{name}", "\"{path}\"", "a{folder}b"] {
                assert!(
                    matches!(
                        command(program, value).check(),
                        Err(CommandError::ShellValue(_))
                    ),
                    "{program} {value}"
                );
            }
        }
        assert_eq!(command(r"C:\cmd\tool.exe", "{name}").check(), Ok(()));
    }

    #[test]
    fn a_name_that_looks_like_an_option_is_refused() {
        let process = target("-x.exe", Some(r"C:\-x.exe"));
        let refused = Err(CommandError::OptionName("-x.exe".to_string()));
        assert_eq!(arguments("{name}", &process), refused);
        // Not at the start of an argument, it cannot be mistaken.
        assert_eq!(
            arguments("--name={name}", &process).unwrap(),
            ["--name=-x.exe"]
        );
        assert_eq!(arguments("{path}", &process).unwrap(), [r"C:\-x.exe"]);
    }

    #[test]
    fn an_unknown_path_is_refused() {
        for path in [None, Some("")] {
            let process = target("System", path);
            for options in ["{path}", "{folder}"] {
                let error = Err(CommandError::NoPath("System".to_string()));
                assert_eq!(arguments(options, &process), error);
            }
            assert_eq!(arguments("{pid}", &process).unwrap(), ["4412"]);
        }
        let without = command(r"C:\a.exe", "{pid}");
        assert!(without.needs_process());
        assert_eq!(without.prepare(None), Err(CommandError::NoProcess));
        let plain = command(r"C:\a.exe", "-n");
        assert!(!plain.needs_process());
        assert_eq!(plain.prepare(None).unwrap().folder.as_deref(), Some(r"C:\"));
    }

    #[test]
    fn a_waiting_command_cannot_be_prepared() {
        let mut waiting = command(r"C:\a.exe", "");
        waiting.approval = Approval::Waiting {
            from: "A tool".to_string(),
            replaces: None,
        };
        assert_eq!(waiting.prepare(None), Err(CommandError::Waiting));
        // The person has to see what it would run.
        assert_eq!(
            waiting.preview(None).unwrap().command_line(),
            r#""C:\a.exe""#
        );
    }

    #[test]
    fn the_command_line_quotes_backslashes_and_quotes() {
        let prepared = Prepared {
            program: r"C:\My Apps\a.exe".to_string(),
            arguments: ["b", "c d", "", r"e f\", r#"g\"h"#, r"i\j"]
                .map(str::to_string)
                .to_vec(),
            folder: None,
        };
        assert_eq!(
            prepared.command_line(),
            r#""C:\My Apps\a.exe" b "c d" "" "e f\\" "g\\\"h" i\j"#
        );
        // Reading the options back gives the same arguments.
        let options = prepared.command_line();
        let options = options.strip_prefix(r#""C:\My Apps\a.exe""#).unwrap();
        assert_eq!(split_options(options).unwrap(), prepared.arguments);
    }
}
