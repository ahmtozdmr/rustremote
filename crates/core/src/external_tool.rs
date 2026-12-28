//! External tools: the user's own programs in the menu of a host.
//!
//! The arguments are a template with variables of the host, such as
//! `-ssh {{user}}@{{host}}`. There is no variable for the password on purpose:
//! every program on the computer can read the command line of the others.

use std::cell::RefCell;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Longest accepted name, in characters.
const MAX_NAME: usize = 80;
/// Longest accepted program path or argument line, in characters.
const MAX_TEXT: usize = 2_000;
/// Most tools that are stored.
pub const MAX_TOOLS: usize = 200;

/// Words that ask for a secret, for an answer that says why there is none.
const SECRETS: [&str; 14] = [
    "password",
    "passwd",
    "pass",
    "pwd",
    "parola",
    "sifre",
    "secret",
    "passwort",
    "kennwort",
    "contrasena",
    "clave",
    "motdepasse",
    "mot_de_passe",
    "senha",
];

/// A program the user can start for a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalTool {
    /// Unique identifier.
    pub id: Uuid,
    /// Text in the menu.
    pub name: String,
    /// Path or name of the program; may contain `%ENVIRONMENT%` variables.
    pub program: String,
    /// Arguments with `{{variables}}`; double quotes keep spaces together.
    #[serde(default)]
    pub args: String,
    /// Run in a command window that stays open, for programs such as `ping`.
    #[serde(default)]
    pub console: bool,
}

/// What a tool can be told about a host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolHost {
    /// Address without scheme and port.
    pub host: String,
    /// TCP port of the connection.
    pub port: u16,
    /// User name, empty if there is none.
    pub user: String,
    /// Windows domain, empty if there is none.
    pub domain: String,
    /// Name in the tree.
    pub name: String,
}

/// A program and its arguments, ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCommand {
    /// Program to start.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
}

/// Why a tool cannot be stored or started.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ToolError {
    /// Name or program is missing.
    #[error("name and program are required")]
    Empty,
    /// A text is longer than allowed, or there are too many tools.
    #[error("the text is too long")]
    TooLong,
    /// Line breaks and other control characters.
    #[error("the text contains control characters")]
    ControlCharacters,
    /// The program field has variables or quotes; those belong to the arguments.
    #[error("the program must be a plain path")]
    BadProgram,
    /// A double quote is not closed.
    #[error("a double quote is not closed")]
    OpenQuote,
    /// A variable for a password.
    #[error("{0}")]
    Password(String),
    /// A variable nobody knows.
    #[error("{0}")]
    UnknownVariable(String),
    /// The host has nothing to put in for a variable.
    #[error("{0}")]
    NoValue(String),
    /// The value could mean something else to the program than a value.
    #[error("{0}")]
    UnsafeValue(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variable {
    Host,
    Port,
    User,
    Domain,
    Name,
}

impl Variable {
    fn parse(name: &str) -> Result<Self, ToolError> {
        let folded: String = name
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| match c {
                'ı' => 'i',
                'ş' => 's',
                'ñ' => 'n',
                other => other,
            })
            .collect();
        match folded.as_str() {
            "host" | "ip" => Ok(Self::Host),
            "port" => Ok(Self::Port),
            "user" | "username" | "kullanici" | "benutzer" | "usuario" | "usuário"
            | "utilisateur" => Ok(Self::User),
            "domain" => Ok(Self::Domain),
            "name" | "ad" => Ok(Self::Name),
            other if SECRETS.contains(&other) => Err(ToolError::Password(shown(name))),
            _ => Err(ToolError::UnknownVariable(shown(name))),
        }
    }
}

fn shown(name: &str) -> String {
    format!("{{{{{}}}}}", name.trim())
}

enum Part<'a> {
    Text(&'a str),
    Variable {
        kind: Variable,
        name: &'a str,
        fallback: Option<&'a str>,
    },
}

/// Text and `{{variables}}` of one argument.
fn parts(template: &str) -> Result<Vec<Part<'_>>, ToolError> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((inside, tail)) = after.split_once("}}") else {
            break;
        };
        if !before.is_empty() {
            found.push(Part::Text(before));
        }
        let (name, fallback) = match inside.split_once('=') {
            Some((name, fallback)) => (name, Some(fallback.trim())),
            None => (inside, None),
        };
        found.push(Part::Variable {
            kind: Variable::parse(name)?,
            name,
            fallback,
        });
        rest = tail;
    }
    if !rest.is_empty() {
        found.push(Part::Text(rest));
    }
    Ok(found)
}

/// Split at spaces outside double quotes and outside `{{ }}`. The quotes are
/// dropped, so no argument contains one.
fn split(args: &str) -> Result<Vec<String>, ToolError> {
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    let mut rest = args;
    while let Some(c) = rest.chars().next() {
        if let Some(end) = rest.strip_prefix("{{").and_then(|inner| inner.find("}}")) {
            let (variable, tail) = rest.split_at(end + 4);
            current.get_or_insert_default().push_str(variable);
            rest = tail;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => found.extend(current.take()),
            c => current.get_or_insert_default().push(c),
        }
    }
    if quoted {
        return Err(ToolError::OpenQuote);
    }
    found.extend(current);
    Ok(found)
}

/// Replace `%NAME%` with the environment variable; unknown ones stay.
fn expand(text: &str, env: &impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let value = after
            .split_once('%')
            .filter(|(name, _)| !name.is_empty())
            .and_then(|(name, tail)| Some((env(name)?, tail)));
        match value {
            Some((value, tail)) => {
                out.push_str(&value);
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Characters `cmd.exe` and batch files give a meaning, even inside quotes.
/// Hosts and names often come from an imported list, not from the user.
fn means_something(c: char) -> bool {
    c.is_control() || matches!(c, '"' | '%' | '!' | '&' | '|' | '<' | '>' | '^')
}

/// Characters that end the quotes around a text in a line for `cmd.exe`, or are
/// replaced inside them. The others mean nothing there, and a folder may well be
/// called `R&D`.
fn leaves_quotes(c: char) -> bool {
    c.is_control() || matches!(c, '"' | '%')
}

/// Characters PowerShell or `sh` would run something with, if the tool is one
/// of them and the value stands in its command.
fn runs_something(c: char) -> bool {
    matches!(c, ';' | '`' | '(' | ')')
}

/// Whether `text` can be an address: a name, IPv4 or IPv6.
fn is_address(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'))
}

impl ToolHost {
    fn value(&self, kind: Variable) -> String {
        match kind {
            Variable::Host => self.host.trim().to_owned(),
            Variable::Port => self.port.to_string(),
            Variable::User => self.user.trim().to_owned(),
            Variable::Domain => self.domain.trim().to_owned(),
            // A label: leaving a character out changes nothing.
            Variable::Name => self
                .name
                .replace(|c| means_something(c) || runs_something(c) || c == '$', " ")
                .trim_matches([' ', '-', '/'])
                .to_owned(),
        }
    }
}

fn line(text: &str, max: usize) -> Result<String, ToolError> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(ToolError::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(ToolError::ControlCharacters);
    }
    Ok(text.to_owned())
}

impl ExternalTool {
    /// The tool as it is stored, or why it cannot be.
    pub fn checked(self) -> Result<Self, ToolError> {
        let name = line(&self.name, MAX_NAME)?;
        // "Copy as path" in File Explorer puts quotes around it.
        let program = line(&self.program, MAX_TEXT)?;
        let program = program
            .strip_prefix('"')
            .and_then(|p| p.strip_suffix('"'))
            .map_or(program.as_str(), str::trim)
            .to_owned();
        let args = line(&self.args, MAX_TEXT)?;
        if name.is_empty() || program.is_empty() {
            return Err(ToolError::Empty);
        }
        if program.contains('"') || program.contains("{{") {
            return Err(ToolError::BadProgram);
        }
        for arg in split(&args)? {
            parts(&arg)?;
        }
        Ok(Self {
            id: self.id,
            name,
            program,
            args,
            console: self.console,
        })
    }

    /// Fill the template for `host`. A value never becomes more than the
    /// argument it stands in, nor an option of the program.
    pub fn command(
        &self,
        host: &ToolHost,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<ToolCommand, ToolError> {
        // In a command window `cmd.exe` reads the line once more.
        let expand = |text: &str| {
            let unsafe_name = RefCell::new(None);
            let expanded = expand(text, &|name: &str| {
                let value = env(name)?;
                if self.console && value.contains(leaves_quotes) {
                    unsafe_name.replace(Some(format!("%{name}%")));
                }
                Some(value)
            });
            match unsafe_name.into_inner() {
                Some(name) => Err(ToolError::UnsafeValue(name)),
                None => Ok(expanded),
            }
        };
        let mut args = Vec::new();
        for template in split(&self.args)? {
            let mut arg = String::new();
            for part in parts(&template)? {
                let (kind, name, fallback) = match part {
                    Part::Text(text) => {
                        arg.push_str(&expand(text)?);
                        continue;
                    }
                    Part::Variable {
                        kind,
                        name,
                        fallback,
                    } => (kind, name, fallback),
                };
                let value = host.value(kind);
                if value.is_empty() {
                    // Without it the next argument would take its place.
                    let fallback = fallback.ok_or_else(|| ToolError::NoValue(shown(name)))?;
                    if self.console && fallback.contains(means_something) {
                        return Err(ToolError::UnsafeValue(shown(name)));
                    }
                    arg.push_str(fallback);
                    continue;
                }
                let refused = value.contains(means_something)
                    || value.contains(runs_something) && kind != Variable::Name
                    || kind == Variable::Host && !is_address(&value);
                if refused || value.starts_with(['-', '/']) {
                    return Err(ToolError::UnsafeValue(shown(name)));
                }
                arg.push_str(&value);
            }
            args.push(arg);
        }
        Ok(ToolCommand {
            program: expand(&self.program)?,
            args,
        })
    }
}

/// One argument as Windows programs take their command line apart.
fn windows_arg(arg: &str) -> String {
    let plain =
        |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '\\' | '@');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_owned();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // Backslashes before a quote count twice.
                out.push_str(&"\\".repeat(backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(backslashes));
    out.push('"');
    out
}

impl ToolCommand {
    /// The arguments as one Windows command line.
    pub fn windows_args(&self) -> String {
        let args: Vec<_> = self.args.iter().map(|a| windows_arg(a)).collect();
        args.join(" ")
    }

    /// Arguments for `cmd.exe` that run the program and keep the window open.
    /// `/s` takes off the outer quotes and leaves everything else as it is.
    pub fn console_args(&self) -> String {
        let args = self.windows_args();
        let space = if args.is_empty() { "" } else { " " };
        format!("/d /s /k \"\"{}\"{space}{args}\"", self.program)
    }

    /// Folder of the program, if a full path was given.
    pub fn folder(&self) -> Option<&Path> {
        let path = Path::new(&self.program);
        path.is_absolute().then(|| path.parent()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(program: &str, args: &str) -> ExternalTool {
        ExternalTool {
            id: Uuid::nil(),
            name: "Tool".into(),
            program: program.into(),
            args: args.into(),
            console: false,
        }
    }

    fn host() -> ToolHost {
        ToolHost {
            host: "192.0.2.5".into(),
            port: 2222,
            user: "root".into(),
            domain: String::new(),
            name: "Core switch".into(),
        }
    }

    fn args(template: &str, host: &ToolHost) -> Result<Vec<String>, ToolError> {
        tool("x", template)
            .command(host, |_| None)
            .map(|command| command.args)
    }

    #[test]
    fn variables_are_filled_in() {
        assert_eq!(
            args("-ssh {{user}}@{{ HOST }} -P {{port}}", &host()).unwrap(),
            ["-ssh", "root@192.0.2.5", "-P", "2222"]
        );
        assert_eq!(
            args(r#"-k -f "host {{ip}}" -t {{ad}}"#, &host()).unwrap(),
            ["-k", "-f", "host 192.0.2.5", "-t", "Core switch"]
        );
        assert_eq!(args(r#"  a  "" "#, &host()).unwrap(), ["a", ""]);
        assert!(args("", &host()).unwrap().is_empty());
        // Not a variable.
        assert_eq!(args("{x} {{host", &host()).unwrap(), ["{x}", "{{host"]);
    }

    #[test]
    fn a_missing_value_uses_the_default_or_stops() {
        let mut nobody = host();
        nobody.user.clear();
        assert_eq!(
            args("{{host}} {{user=net admin}}", &nobody).unwrap(),
            ["192.0.2.5", "net admin"]
        );
        assert_eq!(
            args("-l {{user}} {{host}}", &nobody),
            Err(ToolError::NoValue("{{user}}".into()))
        );
        assert_eq!(args("{{user=admin}}", &host()).unwrap(), ["root"]);
    }

    #[test]
    fn a_value_stays_a_value() {
        for bad in [
            "a & calc",
            "a|b",
            "%PATH%",
            "a\"b",
            "a^b",
            "a!b!",
            "a>b",
            "-oProxyCommand=calc",
            "/s",
            "a\nb",
            "a;calc",
            "$(calc)",
            "a`calc`",
            "a b",
            "$x",
        ] {
            let mut bad_host = host();
            bad_host.host = bad.into();
            assert_eq!(
                args("{{host}}", &bad_host),
                Err(ToolError::UnsafeValue("{{host}}".into())),
                "{bad}"
            );
        }
        for good in [
            "srv-1.example.org",
            "10.0.0.1",
            "fe80::1",
            "[::1]",
            "şube_1",
        ] {
            let mut fine = host();
            fine.host = good.into();
            assert_eq!(args("{{host}}", &fine).unwrap(), [good]);
        }
        let mut bad_user = host();
        bad_user.user = "a;calc".into();
        assert!(args("{{user}}", &bad_user).is_err());
        bad_user.user = "svc$".into();
        assert_eq!(args("{{user}}", &bad_user).unwrap(), ["svc$"]);
        // Spaces do not make a second argument, a label loses what is unsafe.
        let mut odd = host();
        odd.user = "a b".into();
        odd.name = "-R&D \"x\"".into();
        assert_eq!(args("{{user}} {{name}}", &odd).unwrap(), ["a b", "R D  x"]);
        // A value is not a template.
        odd.user = "{{host}}".into();
        assert_eq!(args("{{user}}", &odd).unwrap(), ["{{host}}"]);
    }

    #[test]
    fn there_is_no_password_variable() {
        for name in [
            "password",
            "Parola",
            "şifre",
            "ŞİFRE",
            "pwd",
            "contraseña",
            "Senha",
        ] {
            let text = format!("-pw {{{{{name}}}}}");
            let refused = tool("putty", &text).checked();
            // `İ` is two characters in lower case; refused either way.
            assert!(
                matches!(
                    refused,
                    Err(ToolError::Password(_) | ToolError::UnknownVariable(_))
                ),
                "{name}"
            );
        }
        assert_eq!(
            tool("putty", "{{şifre}}").checked(),
            Err(ToolError::Password("{{şifre}}".into()))
        );
        assert_eq!(
            tool("putty", "{{hots}}").checked(),
            Err(ToolError::UnknownVariable("{{hots}}".into()))
        );
    }

    #[test]
    fn tools_are_checked() {
        let saved = tool(r#" "C:\Program Files\x.exe" "#, " {{host}} ").checked();
        let saved = saved.unwrap();
        assert_eq!(saved.program, r"C:\Program Files\x.exe");
        assert_eq!(saved.args, "{{host}}");
        assert_eq!(tool(" ", "").checked(), Err(ToolError::Empty));
        assert_eq!(tool("{{host}}", "").checked(), Err(ToolError::BadProgram));
        assert_eq!(tool("x", "a \"b").checked(), Err(ToolError::OpenQuote));
        assert_eq!(
            tool("x", "a\nb").checked(),
            Err(ToolError::ControlCharacters)
        );
        assert_eq!(
            tool(&"x".repeat(2_001), "").checked(),
            Err(ToolError::TooLong)
        );
    }

    #[test]
    fn environment_variables_come_from_the_tool_only() {
        let env = |name: &str| (name == "ProgramFiles").then(|| r"C:\Program Files".to_owned());
        let command = tool(r"%ProgramFiles%\x.exe", "%ProgramFiles%\\a 100% %nope%")
            .command(&host(), env)
            .unwrap();
        assert_eq!(command.program, r"C:\Program Files\x.exe");
        assert_eq!(command.args, [r"C:\Program Files\a", "100%", "%nope%"]);
    }

    #[test]
    fn a_command_window_takes_only_text_that_stays_inside_its_quotes() {
        let run = |program: &str, args: &str, console: bool, value: &str| {
            let mut tool = tool(program, args);
            tool.console = console;
            let mut nobody = host();
            nobody.user.clear();
            tool.command(&nobody, |name| (name == "X").then(|| value.to_owned()))
        };
        let refused = |name: &str| Err(ToolError::UnsafeValue(name.into()));
        for bad in ["a&calc", "a|b", "a^b", "a%PATH%", "a!b!", "a>b"] {
            let args = format!("{{{{user={bad}}}}}");
            assert_eq!(run("x", &args, true, ""), refused("{{user}}"), "{bad}");
            // Without a command window nothing else reads the line.
            assert_eq!(run("x", &args, false, "").unwrap().args, [bad]);
        }
        let fine = run("x", "{{user=net admin}}", true, "").unwrap();
        assert_eq!(fine.args, ["net admin"]);

        for bad in ["C:\\a\" & calc & \"", "%PATH%", "a\nb"] {
            assert_eq!(run(r"%X%\x.exe", "", true, bad), refused("%X%"), "{bad}");
            assert_eq!(run("x", "-f %X%", true, bad), refused("%X%"), "{bad}");
            assert!(run(r"%X%\x.exe", "-f %X%", false, bad).is_ok());
        }
        let folder = run(r"%X%\x.exe", "%X%", true, r"C:\R&D").unwrap();
        assert_eq!(
            folder.console_args(),
            r#"/d /s /k ""C:\R&D\x.exe" "C:\R&D"""#
        );
    }

    #[test]
    fn windows_command_lines() {
        let command = ToolCommand {
            program: r"C:\Program Files\x.exe".into(),
            args: ["-t", "a b", "", r"C:\my dir\", "a&b", "ssh://r@h:22/"]
                .map(Into::into)
                .to_vec(),
        };
        assert_eq!(
            command.windows_args(),
            r#"-t "a b" "" "C:\my dir\\" "a&b" ssh://r@h:22/"#
        );
        let ping = ToolCommand {
            program: "ping".into(),
            args: vec!["-t".into(), "192.0.2.5".into()],
        };
        assert_eq!(ping.console_args(), r#"/d /s /k ""ping" -t 192.0.2.5""#);
        assert_eq!(ping.folder(), None);
    }
}
