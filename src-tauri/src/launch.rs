//! Start a program of the user, with or without a command window.

use rustremote_core::external_tool::ToolCommand;

use crate::error::{AppError, AppResult};

/// Start `command` and do not wait for it. `console`: in a command window that
/// stays open when the program has ended.
pub fn launch(command: &ToolCommand, console: bool) -> AppResult<()> {
    if console {
        in_console(command)
    } else {
        directly(command)
    }
}

fn spawn_error(program: &str, err: &std::io::Error) -> AppError {
    match err.kind() {
        std::io::ErrorKind::NotFound => AppError::ProgramNotFound(program.to_owned()),
        _ => AppError::Io(format!("{program}: {err}")),
    }
}

#[cfg(windows)]
fn in_console(command: &ToolCommand) -> AppResult<()> {
    use std::os::windows::process::CommandExt as _;
    use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;

    let mut cmd = std::process::Command::new(rustremote_proto_rdp::system_program("cmd.exe"));
    cmd.raw_arg(command.console_args())
        .creation_flags(CREATE_NEW_CONSOLE.0)
        // Or a `ping.exe` lying in the current folder would come first.
        .env("NoDefaultCurrentDirectoryInExePath", "1");
    if let Some(folder) = command.folder() {
        cmd.current_dir(folder);
    }
    cmd.spawn()
        .map(drop)
        .map_err(|err| spawn_error("cmd.exe", &err))
}

/// Through the shell and not as a child process: that also finds registered
/// programs, opens shortcuts and `.msc` files, and asks for administrator
/// rights where a program needs them.
#[cfg(windows)]
fn directly(command: &ToolCommand) -> AppResult<()> {
    use windows::core::{HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file = HSTRING::from(&command.program);
    let args = HSTRING::from(command.windows_args());
    let folder = HSTRING::from(command.folder().unwrap_or(std::path::Path::new("")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        lpDirectory: if folder.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(folder.as_ptr())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call, and COM is only given back if this
    // thread got it here.
    let result = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        result
    };
    result.map_err(|err| {
        let is = |code: windows::Win32::Foundation::WIN32_ERROR| {
            err.code() == HRESULT::from_win32(code.0)
        };
        if is(ERROR_CANCELLED) {
            AppError::Cancelled
        } else if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
            AppError::ProgramNotFound(command.program.clone())
        } else {
            AppError::Io(format!("{}: {err}", command.program))
        }
    })
}

#[cfg(not(windows))]
fn directly(command: &ToolCommand) -> AppResult<()> {
    #[cfg(target_os = "macos")]
    if command.program.ends_with(".app") && std::path::Path::new(&command.program).is_dir() {
        // A program of macOS is a folder, which only the system can start.
        let mut process = std::process::Command::new("/usr/bin/open");
        process.args(["-n", "-a", &command.program, "--args"]);
        process.args(&command.args);
        return spawn(process, &command.program);
    }
    let mut process = std::process::Command::new(&command.program);
    process.args(&command.args);
    if let Some(folder) = command.folder() {
        process.current_dir(folder);
    }
    spawn(process, &command.program)
}

/// Terminal windows and what comes before the command to run in them.
#[cfg(not(any(windows, target_os = "macos")))]
const TERMINALS: [(&str, &str); 5] = [
    ("x-terminal-emulator", "-e"),
    ("gnome-terminal", "--"),
    ("konsole", "-e"),
    ("xfce4-terminal", "-x"),
    ("xterm", "-e"),
];

/// Terminal runs a file, not a command: one that removes itself first, because
/// the arguments in it are nobody else's business.
#[cfg(target_os = "macos")]
fn in_console(command: &ToolCommand) -> AppResult<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let name = format!("rustremote-{}.command", uuid::Uuid::new_v4());
    let path = std::env::temp_dir().join(name);
    let failed = |err: std::io::Error| AppError::Io(err.to_string());
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)
        .and_then(|mut file| file.write_all(terminal_script(command).as_bytes()))
        .map_err(failed)?;
    let mut process = std::process::Command::new("/usr/bin/open");
    process.args(["-a", "Terminal"]).arg(&path);
    spawn(process, "Terminal")
}

/// What the Terminal window runs; it stays open with a shell afterwards.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn terminal_script(command: &ToolCommand) -> String {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let mut script = String::from("#!/bin/sh\nrm -f -- \"$0\"\n");
    if let Some(folder) = command.folder() {
        script += &format!("cd -- {} || exit\n", quoted(&folder.to_string_lossy()));
    }
    script += &quoted(&command.program);
    for arg in &command.args {
        script.push(' ');
        script += &quoted(arg);
    }
    script + "\nexec \"${SHELL:-/bin/zsh}\"\n"
}

#[cfg(not(any(windows, target_os = "macos")))]
fn in_console(command: &ToolCommand) -> AppResult<()> {
    for (terminal, run) in TERMINALS {
        let mut process = std::process::Command::new(terminal);
        process
            .args([run, "sh", "-c", r#""$@"; exec "${SHELL:-sh}""#, "sh"])
            .arg(&command.program)
            .args(&command.args);
        match spawn(process, terminal) {
            Err(AppError::ProgramNotFound(_)) => {}
            other => return other,
        }
    }
    Err(AppError::ProgramNotFound("x-terminal-emulator".into()))
}

#[cfg(not(windows))]
fn spawn(mut process: std::process::Command, program: &str) -> AppResult<()> {
    let mut child = process.spawn().map_err(|err| spawn_error(program, &err))?;
    // Someone has to collect it when it ends.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_not_there_is_named() {
        let command = ToolCommand {
            program: "/nowhere/winbox".into(),
            args: Vec::new(),
        };
        assert!(matches!(
            launch(&command, false),
            Err(AppError::ProgramNotFound(program)) if program == "/nowhere/winbox"
        ));
    }

    #[test]
    fn a_terminal_script_keeps_the_arguments_and_removes_itself() {
        let dir = std::env::temp_dir().join(format!("rr-script-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let script = dir.join("it's.command");
        let command = ToolCommand {
            program: "printf".into(),
            args: ["%s\n", "a b", "$(id)", "it's", "`id`", "\\"]
                .map(String::from)
                .into(),
        };
        std::fs::write(&script, terminal_script(&command)).unwrap();
        let done = std::process::Command::new("sh")
            .arg(&script)
            .env("SHELL", "true")
            .output()
            .unwrap();
        assert!(!script.exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&done.stdout),
            "a b\n$(id)\nit's\n`id`\n\\\n"
        );
    }

    #[test]
    fn arguments_arrive_unchanged() {
        let dir = std::env::temp_dir().join(format!("rr-launch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let out = dir.join("out");
        let command = ToolCommand {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                r#"printf '%s\n' "$@" > "$0.tmp"; mv "$0.tmp" "$0""#.into(),
                out.display().to_string(),
                "a b".into(),
                "$(id)".into(),
            ],
        };
        launch(&command, false).unwrap();
        let mut text = String::new();
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if let Ok(found) = std::fs::read_to_string(&out) {
                text = found;
                break;
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(text, "a b\n$(id)\n");
    }
}
