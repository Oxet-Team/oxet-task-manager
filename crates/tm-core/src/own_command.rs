//! Commands people add to the menus and toolbars themselves.
//!
//! Programs choose their own names and paths, so those are only ever filled
//! into arguments that were already split, and quoted afterwards. Nothing here
//! starts anything.

use std::fmt;

use crate::command::ProcessTarget;

pub const MAX_COMMAND_NAME: usize = 30;
const MAX_TEXT: usize = 2000;
const PROGRAM_FILES: [&str; 4] = [".exe", ".com", ".bat", ".cmd"];
const PLACEHOLDERS: [&str; 4] = ["{pid}", "{name}", "{path}", "{folder}"];
/// Programs that read their options as commands, like batch files do.
const SHELLS: [&str; 20] = [
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "bash",
    "git-bash",
    "git-cmd",
    "sh",
    "dash",
    "zsh",
    "fish",
    "nu",
    "conhost",
    "openconsole",
    "forfiles",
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
    /// The options as one text, the way they were typed. Only what came from
    /// the process is quoted where it needs to be.
    pub options: String,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    EmptyName,
    NameTooLong,
    NoProgram,
    ProgramPath,
    /// Not a program file.
    ProgramKind,
    FolderPath,
    TooLong,
    Characters,
    OpenQuote,
    /// Something a batch file would run instead of getting it.
    BatchText,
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
            Self::ProgramKind => {
                f.write_str("Choose a program file: .exe, .com, .bat or .cmd.")
            }
            Self::BatchText => f.write_str(
                "Batch files can't be given %, or & | < > ^ outside quotes, because Windows would read those as commands.",
            ),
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

/// One argument, as typed and as a program reads it.
struct Argument<'a> {
    raw: &'a str,
    text: String,
}

/// Split options the way Windows programs do: at spaces outside quotes, with
/// `\"` for a quote.
fn split_options(options: &str) -> Result<Vec<Argument<'_>>, CommandError> {
    let mut arguments = Vec::new();
    let mut current: Option<(usize, String)> = None;
    let mut quoted = false;
    let mut chars = options.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if matches!(c, ' ' | '\t') && !quoted {
            if let Some((start, text)) = current.take() {
                let raw = &options[start..at];
                arguments.push(Argument { raw, text });
            }
            continue;
        }
        let (_, text) = current.get_or_insert_with(|| (at, String::new()));
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.next_if(|(_, next)| *next == '\\').is_some() {
                    slashes += 1;
                }
                if chars.peek().is_some_and(|(_, next)| *next == '"') {
                    text.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        text.push('"');
                    }
                } else {
                    text.extend(std::iter::repeat_n('\\', slashes));
                }
            }
            '"' if quoted && chars.next_if(|(_, next)| *next == '"').is_some() => text.push('"'),
            '"' => quoted = !quoted,
            _ => text.push(c),
        }
    }
    if quoted {
        return Err(CommandError::OpenQuote);
    }
    if let Some((start, text)) = current {
        let raw = &options[start..];
        arguments.push(Argument { raw, text });
    }
    Ok(arguments)
}

/// Whether a batch file gets this text as it is, instead of `cmd.exe` acting
/// on it. For `cmd.exe` every quote opens or closes, also after a backslash.
fn is_safe_for_batch(options: &str) -> bool {
    let mut quoted = false;
    options.chars().all(|c| match c {
        '"' => {
            quoted = !quoted;
            true
        }
        '%' => false,
        '&' | '|' | '<' | '>' | '^' => quoted,
        _ => true,
    })
}

fn is_plain(text: &str) -> bool {
    !text.is_empty() && !text.contains([' ', '\t', '\n', '\u{b}', '"'])
}

/// Write text inside quotes. `closes` when a quote follows.
fn push_escaped(line: &mut String, text: &str, closes: bool) {
    let mut slashes = 0;
    for c in text.chars() {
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
    let count = if closes { slashes * 2 } else { slashes };
    line.extend(std::iter::repeat_n('\\', count));
}

/// One argument in quotes, so that Windows programs read back the same text.
fn quoted_argument(text: &str) -> String {
    let mut line = "\"".to_string();
    push_escaped(&mut line, text, true);
    line.push('"');
    line
}

/// Put values into an argument the way it was typed, because some programs
/// read quotes in places of their own, such as `DIR="C:\My Apps"`.
fn fill_typed(
    raw: &str,
    value: impl Fn(&str) -> Result<String, CommandError>,
) -> Result<String, CommandError> {
    let mut line = String::new();
    let mut quoted = false;
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if let Some(name) = PLACEHOLDERS.iter().find(|name| rest.starts_with(**name)) {
            let text = value(name)?;
            rest = &rest[name.len()..];
            if quoted {
                let closes = rest.trim_start_matches('\\').starts_with('"');
                push_escaped(&mut line, &text, closes);
            } else if is_plain(&text) {
                line.push_str(&text);
            } else {
                let slashes = line.len() - line.trim_end_matches('\\').len();
                line.extend(std::iter::repeat_n('\\', slashes));
                line.push_str(&quoted_argument(&text));
            }
            continue;
        }
        let mut taken = c.len_utf8();
        if c == '\\' {
            let slashes = rest.len() - rest.trim_start_matches('\\').len();
            let escapes = slashes % 2 == 1 && rest[slashes..].starts_with('"');
            taken = slashes + usize::from(escapes);
        } else if c == '"' {
            quoted = !quoted;
        }
        line.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    Ok(line)
}

/// The argument with its values, checked to be read back as intended.
fn fill_argument(
    argument: &Argument,
    target: Option<&CommandTarget>,
) -> Result<String, CommandError> {
    if !has_placeholder(&argument.text) {
        return Ok(argument.raw.to_string());
    }
    let wanted = fill(&argument.text, target)?;
    let typed = fill_typed(argument.raw, |name| value_of(name, target))?;
    let read = split_options(&typed);
    let same = read.is_ok_and(|read| matches!(read.as_slice(), [one] if one.text == wanted));
    Ok(if same {
        typed
    } else {
        quoted_argument(&wanted)
    })
}

fn has_placeholder(text: &str) -> bool {
    PLACEHOLDERS.iter().any(|value| text.contains(value))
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
        let hidden = |c: char| c.is_control() || crate::model::is_hidden(c);
        if texts.iter().any(|text| text.chars().any(hidden)) {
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
        let name = file_name(&self.program).to_ascii_lowercase();
        if !PROGRAM_FILES.iter().any(|ending| name.ends_with(ending)) {
            return Err(CommandError::ProgramKind);
        }
        let batch = is_batch(&self.program);
        // `cmd.exe` replaces what is between two of them.
        let variables = self.program.matches('%').count() > 1;
        if batch && (variables || !is_safe_for_batch(&self.options)) {
            return Err(CommandError::BatchText);
        }
        let chosen_by_programs = ["{name}", "{path}", "{folder}"];
        // Looked for after splitting, because `{na"me}` becomes one there.
        let arguments = split_options(&self.options)?;
        if reads_commands(&self.program)
            && arguments.iter().any(|argument| {
                chosen_by_programs
                    .iter()
                    .any(|value| argument.text.contains(value))
            })
        {
            let program = file_name(&self.program).to_string();
            return Err(CommandError::ShellValue(program));
        }
        Ok(())
    }

    /// Whether it uses something of the selected process.
    pub fn needs_process(&self) -> bool {
        split_options(&self.options).is_ok_and(|arguments| {
            arguments
                .iter()
                .any(|argument| has_placeholder(&argument.text))
        })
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
        let options: Vec<String> = split_options(&self.options)?
            .iter()
            .map(|argument| fill_argument(argument, target))
            .collect::<Result<_, _>>()?;
        let folder = if self.folder.is_empty() {
            folder_of(&self.program)
        } else {
            &self.folder
        };
        Ok(Prepared {
            program: self.program.clone(),
            options: options.join(" "),
            folder: (!folder.is_empty()).then(|| folder.to_string()),
        })
    }
}

/// What a placeholder stands for.
fn value_of(placeholder: &str, target: Option<&CommandTarget>) -> Result<String, CommandError> {
    let target = target.ok_or(CommandError::NoProcess)?;
    let name = &target.process.name;
    let path = || {
        target
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| CommandError::NoPath(name.clone()))
    };
    Ok(match placeholder {
        "{pid}" => target.process.key.pid.to_string(),
        "{name}" => name.clone(),
        "{path}" => path()?.to_string(),
        _ => folder_of(path()?).to_string(),
    })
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
        let text = value_of(value, target)?;
        if *value == "{name}" && filled.is_empty() && text.starts_with(['-', '/']) {
            return Err(CommandError::OptionName(text));
        }
        filled.push_str(&text);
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

    /// The arguments a program reads from the options.
    pub fn arguments(&self) -> Vec<String> {
        split_options(&self.options)
            .map(|arguments| {
                arguments
                    .into_iter()
                    .map(|argument| argument.text)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The whole command as Windows gets it, and as people see it.
    pub fn command_line(&self) -> String {
        format!("\"{}\" {}", self.program, self.options)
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
            .map(|prepared| prepared.arguments())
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
        let split = |options: &str| -> Vec<String> {
            let arguments = split_options(options).unwrap();
            arguments
                .into_iter()
                .map(|argument| argument.text)
                .collect()
        };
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
            r"C:\Program Files\Git\git-bash.exe",
            r"C:\Windows\System32\forfiles.exe",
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

    fn line(program: &str, options: &str, process: &CommandTarget) -> String {
        let prepared = command(program, options).prepare(Some(process)).unwrap();
        prepared
            .command_line()
            .strip_prefix(&format!("\"{program}\" "))
            .unwrap()
            .to_string()
    }

    #[test]
    fn options_stay_the_way_they_were_typed() {
        let process = target("demo app.exe", Some(r"C:\My Apps\demo app.exe"));
        let tool = |options: &str| line(r"C:\a.exe", options, &process);
        for options in [r#"/i x.msi DIR="C:\My Apps" "a&b""#, r#"-c "say \"hi\"""#] {
            assert_eq!(tool(options), options);
        }
        assert_eq!(
            tool(r#"/select,"{path}""#),
            r#"/select,"C:\My Apps\demo app.exe""#
        );
        assert_eq!(
            tool("/select,{path} {pid}"),
            r#"/select,"C:\My Apps\demo app.exe" 4412"#
        );
    }

    #[test]
    fn filled_in_values_are_read_back_whatever_is_around_them() {
        let names = [
            "a.exe",
            "two words.exe",
            r#"a" & calc & ".exe"#,
            r"ends in slash\",
            r"two words\\",
            "\"",
            "tab\there",
        ];
        let around = [
            "{name}",
            "\"{name}\"",
            "x{name}y",
            "\"x {name} y\"",
            r"C:\dir\{name}",
            r#""C:\dir\{name}""#,
            r#""{name}\\""#,
            "{name}{name}",
            "{name}\"{name}\"",
            "{na\"me}\"",
        ];
        for name in names {
            let process = target(name, None);
            for options in around {
                let typed = split_options(options).unwrap();
                let wanted = typed[0].text.replace("{name}", name);
                let read = arguments(options, &process).unwrap();
                assert_eq!(read, [wanted], "{options} with {name}");
            }
        }
    }

    #[test]
    fn a_batch_file_is_never_given_something_to_run() {
        let batch = |options: &str| command(r"C:\Tools\run.bat", options).check();
        for options in [
            "a&b",
            "\"a\"&b",
            "a|b",
            "a>b",
            "a^b",
            "%TEMP%",
            "\"100%\"",
            r#""a\"&b""#,
        ] {
            assert_eq!(batch(options), Err(CommandError::BatchText), "{options}");
        }
        for options in ["\"http://x/?a=1&b=2\" {pid}", "/x:1 (a) b,c;d=e"] {
            assert_eq!(batch(options), Ok(()), "{options}");
        }
        let process = target("a.exe", None);
        assert_eq!(line(r"C:\Tools\run.bat", "\"x&y\"", &process), "\"x&y\"");
        let variable = command(r"C:\%TEMP%\run.bat", "").check();
        assert_eq!(variable, Err(CommandError::BatchText));
        assert_eq!(command(r"C:\100% ok\run.bat", "").check(), Ok(()));
    }

    #[test]
    fn a_placeholder_split_by_quotes_does_not_get_around_the_rules() {
        let shell = command(r"C:\Windows\System32\cmd.exe", "/c {na\"me}\"");
        assert!(matches!(shell.check(), Err(CommandError::ShellValue(_))));
        assert!(command(r"C:\a.exe", "{pi\"d}\"").needs_process());
    }

    #[test]
    fn hidden_characters_are_refused_and_shown() {
        for hidden in [
            '\u{202E}',
            '\u{2066}',
            '\u{200B}',
            '\u{FEFF}',
            '\u{3164}',
            '\u{E0041}',
        ] {
            let text = format!("a{hidden}b");
            let mut named = command(r"C:\a.exe", "");
            named.name = text.clone();
            let mut elsewhere = command(r"C:\a.exe", "");
            elsewhere.folder = format!(r"C:\{text}");
            for command in [
                named,
                elsewhere,
                command(r"C:\a.exe", &text),
                command(&format!(r"C:\{text}.exe"), ""),
            ] {
                assert_eq!(command.check(), Err(CommandError::Characters));
            }
            let shown = crate::model::reveal(&text);
            assert!(shown.starts_with("a\\u{") && shown.is_ascii(), "{shown}");
        }
        assert_eq!(crate::model::reveal("ü 日本 é"), "ü 日本 é");
    }

    #[test]
    fn only_program_files_are_started() {
        for program in [r"C:\a.lnk", r"C:\a.txt", r"C:\folder", r"C:\a.exe.url"] {
            let check = command(program, "").check();
            assert_eq!(check, Err(CommandError::ProgramKind), "{program}");
        }
        assert_eq!(command(r"C:\A.EXE", "").check(), Ok(()));
    }
}
