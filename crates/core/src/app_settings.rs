//! Application-wide preferences (UI, terminal, SFTP, display, security).
//!
//! Every struct uses `#[serde(default)]`, so settings saved by an older build
//! (missing fields) or a newer one (unknown fields are ignored) still load.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::id::NodeId;

/// Theme used when nothing (or something unusable) is stored.
pub const DEFAULT_THEME: &str = "dark";

/// What to do when an upload target already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverwritePolicy {
    /// Ask the user each time.
    #[default]
    Ask,
    /// Replace the remote file.
    Overwrite,
    /// Keep the remote file and skip the upload.
    Skip,
}

/// When a paste of several lines is shown before it is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteConfirm {
    /// In every terminal.
    #[default]
    Always,
    /// Not on servers whose shell takes a paste as one text.
    Devices,
    /// Pasted at once, as before.
    Never,
}

/// General UI behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// UI colour theme: an id from the UI's theme registry (`ui/src/themes.ts`)
    /// or `system`. The UI falls back to its default for ids it does not know.
    pub theme: String,
    /// Layout and shape of the UI: an id from `ui/src/looks.ts`, independent of
    /// `theme`. `None` until the first start of a version with looks: the UI then
    /// keeps the classic one for an existing vault and picks a new one otherwise.
    pub look: Option<String>,
    /// Show everything (`true`) or only what most people need. `None` until the
    /// first start of a version with this choice: an existing vault then keeps
    /// seeing everything, a new one starts simple (`ui/src/advanced.ts`).
    pub advanced: Option<bool>,
    /// Offer the team lists in the menus to somebody who has none. Whoever has
    /// one always sees them (`teamOffered` in `ui/src/team.ts`).
    pub team_lists: bool,
    /// Reopen the connections that were open when the app was last closed.
    pub restore_sessions: bool,
    /// Ask before closing the window while sessions are open.
    pub confirm_on_close: bool,
    /// Show a protocol badge (SSH, RDP, ...) on each tab.
    pub tab_show_protocol: bool,
    /// Check the hosts on screen by themselves. The setting was called
    /// `host_status_auto` and on by default up to 0.3.0; under its new name it
    /// is off in every vault until somebody turns it on.
    pub host_check_auto: bool,
    /// Seconds between automatic host checks (`0` = manual only).
    pub host_status_interval_secs: u32,
    /// UI language code (`en`, `tr`, ...); `None` until chosen on first run.
    pub language: Option<String>,
    /// Look for a newer release shortly after the start (at most once a day).
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    /// Offer betas too. Without effect in the Microsoft Store copy.
    pub beta_updates: bool,
    /// A second start with the same data brings the open window to the front.
    #[serde(default = "default_true")]
    pub single_instance: bool,
    /// Show the neon sign while the app starts.
    #[serde(default = "default_true")]
    pub startup_animation: bool,
    /// Play the fluorescent sound with the start-up sign.
    #[serde(default = "default_true")]
    pub startup_sound: bool,
}

fn default_true() -> bool {
    true
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME.into(),
            look: None,
            advanced: None,
            team_lists: false,
            restore_sessions: false,
            confirm_on_close: true,
            tab_show_protocol: false,
            host_check_auto: false,
            host_status_interval_secs: 60,
            language: None,
            check_updates_on_startup: true,
            beta_updates: false,
            single_instance: true,
            startup_animation: true,
            startup_sound: true,
        }
    }
}

/// Terminal (xterm.js) appearance and behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// Colours of the terminal only: a theme id from the UI's registry, or empty
    /// to follow the app theme (also what the UI does for ids it does not know).
    pub theme: String,
    /// CSS font-family list.
    pub font_family: String,
    /// Font size in pixels.
    pub font_size: u16,
    /// Lines kept in the scrollback buffer.
    pub scrollback: u32,
    /// Right click pastes the clipboard into the terminal.
    pub right_click_paste: bool,
    /// Selecting text with the mouse copies it.
    pub copy_on_select: bool,
    /// Colour prompts, commands, state words and addresses in the terminal.
    pub highlight: bool,
    /// When a paste of several lines is shown before it is sent.
    pub paste_confirm: PasteConfirm,
    /// Ask before a terminal with unsaved or uncommitted device changes is closed.
    pub unsaved_warning: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            theme: String::new(),
            font_family: "Cascadia Mono, Consolas, monospace".into(),
            font_size: 14,
            scrollback: 5000,
            right_click_paste: true,
            copy_on_select: false,
            highlight: true,
            paste_confirm: PasteConfirm::Always,
            unsaved_warning: true,
        }
    }
}

/// SFTP panel behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SftpSettings {
    /// Folder the open/save dialogs start in (`None` = OS default).
    pub default_local_dir: Option<String>,
    /// Show dot-files.
    pub show_hidden: bool,
    /// Behaviour when an uploaded file already exists remotely.
    pub overwrite: OverwritePolicy,
    /// KB per second for all transfers together (`0` = no limit).
    pub speed_limit_kb: u32,
    /// Folders on servers, for a quick way back to them. The vault keeps them with
    /// the hosts, not with the other settings. `None`: there are none, or the vault
    /// is locked; saving `None` leaves them as they are.
    pub bookmarks: Option<Vec<FolderBookmark>>,
}

/// A folder on a server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FolderBookmark {
    /// The saved host it belongs to; `None` = offered on every server.
    #[serde(default)]
    pub host: Option<NodeId>,
    /// Absolute path.
    pub path: String,
}

/// More bookmarks than this are not kept.
const MAX_BOOKMARKS: usize = 500;

/// Windows shares of the hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmbSettings {
    /// Offer the shares of a host and the copy between two servers.
    pub enabled: bool,
    /// Use a share only while its connection is encrypted.
    pub require_encryption: bool,
}

impl Default for SmbSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            require_encryption: false,
        }
    }
}

/// RDP / VNC viewer behaviour (default mode and resolution live in the tree defaults).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    /// Reconnect automatically when an embedded RDP/VNC session drops.
    pub auto_reconnect: bool,
    /// Reconnect attempts before giving up.
    pub reconnect_attempts: u8,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            auto_reconnect: true,
            reconnect_attempts: 3,
        }
    }
}

/// Vault security preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecuritySettings {
    /// Lock the vault after this many idle minutes (`0` = never).
    pub auto_lock_minutes: u32,
    /// Ask before trusting the SSH key of a host seen for the first time.
    /// When off it is pinned on first use; a changed key is always refused.
    ///
    /// Up to 0.3.2 this was `confirm_new_host_keys`, off by default. The new name
    /// makes an update ask too: the old "off" was hardly ever a choice.
    pub ask_new_host_keys: bool,
    /// Check the certificate of RDP servers in the embedded modes: one that no
    /// trusted authority has issued has to be confirmed, and again if it changes.
    /// When off they connect without looking at it.
    pub check_rdp_certificates: bool,
    /// Refuse SSH servers that offer nothing but outdated algorithms. A host or
    /// folder can be an exception, see [`crate::protocol::SshAlgorithms`].
    pub modern_ssh_only: bool,
    /// A lock ends every session, as up to 0.3.5. When off they go on behind
    /// the lock screen.
    pub lock_closes_sessions: bool,
    /// Lock together with Windows (Win+L, screen saver).
    pub lock_with_windows: bool,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            auto_lock_minutes: 0,
            ask_new_host_keys: true,
            check_rdp_certificates: true,
            modern_ssh_only: false,
            lock_closes_sessions: false,
            lock_with_windows: false,
        }
    }
}

/// SSH session logging (terminal output only, never keystrokes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingSettings {
    /// Write the output of every SSH session to a log file.
    pub ssh_auto_log: bool,
    /// Log folder (`None` = `logs/` in the app data folder).
    pub dir: Option<String>,
    /// Remove ANSI escape sequences and write plain text.
    pub strip_ansi: bool,
    /// Begin every line with the date and time (plain text only).
    pub timestamps: bool,
    /// Megabytes after which an automatic log goes on in a new file (`0` = never).
    pub max_file_mb: u32,
    /// Lines after which an automatic log goes on in a new file (`0` = never).
    pub max_file_lines: u32,
    /// Megabytes of all automatic logs; the oldest beyond are deleted (`0` = no limit).
    pub max_total_mb: u32,
    /// Days after which automatic logs are deleted (`0` = never).
    pub keep_days: u32,
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            ssh_auto_log: false,
            dir: None,
            strip_ansi: true,
            timestamps: false,
            max_file_mb: 10,
            max_file_lines: 100_000,
            max_total_mb: 1000,
            keep_days: 0,
        }
    }
}

/// How often an automatic backup is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupFrequency {
    /// Once per calendar day.
    #[default]
    Daily,
    /// Every seven days.
    Weekly,
}

/// Automatic encrypted backups (the backup password is stored in the vault).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    /// Take backups automatically while the vault is unlocked.
    pub enabled: bool,
    /// How often.
    pub frequency: BackupFrequency,
    /// Number of automatic backups kept in the folder.
    pub keep: u32,
    /// Backup folder (`None` = `backups/` in the app data folder).
    pub dir: Option<String>,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            frequency: BackupFrequency::Daily,
            keep: 10,
            dir: None,
        }
    }
}

/// Command vault.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandSettings {
    /// Ready-made packs the user switched on or off, by the id of the pack or of
    /// a whole category (`ui/src/packs.ts`). Missing = the default of the UI.
    pub packs: BTreeMap<String, bool>,
}

/// Far more than there are packs.
const MAX_PACK_CHOICES: usize = 500;

/// All application preferences.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// General UI behaviour.
    pub general: GeneralSettings,
    /// Terminal preferences.
    pub terminal: TerminalSettings,
    /// SFTP preferences.
    pub sftp: SftpSettings,
    /// Windows shares.
    pub smb: SmbSettings,
    /// RDP / VNC preferences.
    pub display: DisplaySettings,
    /// Security preferences.
    pub security: SecuritySettings,
    /// SSH session logging.
    pub logging: LoggingSettings,
    /// Automatic backups.
    pub backup: BackupSettings,
    /// Command vault.
    pub commands: CommandSettings,
}

impl AppSettings {
    /// Clamp numeric fields into sane ranges and fill empty strings.
    pub fn normalized(mut self) -> Self {
        let t = &mut self.terminal;
        t.font_size = t.font_size.clamp(8, 32);
        t.scrollback = t.scrollback.clamp(100, 100_000);
        if t.font_family.trim().is_empty() {
            t.font_family = TerminalSettings::default().font_family;
        }
        self.display.reconnect_attempts = self.display.reconnect_attempts.min(10);
        let interval = &mut self.general.host_status_interval_secs;
        if *interval != 0 {
            *interval = (*interval).clamp(15, 3600);
        }
        self.security.auto_lock_minutes = self.security.auto_lock_minutes.min(24 * 60);
        if !is_plain_id(&self.general.theme) {
            self.general.theme = DEFAULT_THEME.into();
        }
        self.general.look = self.general.look.take().filter(|l| is_plain_id(l));
        if !is_plain_id(&self.terminal.theme) {
            self.terminal.theme.clear();
        }
        // Language codes are short lowercase tags such as "en" or "tr".
        self.general.language = self
            .general
            .language
            .take()
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| {
                !l.is_empty()
                    && l.len() <= 8
                    && l.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
            });
        if self
            .logging
            .dir
            .as_deref()
            .is_some_and(|d| d.trim().is_empty())
        {
            self.logging.dir = None;
        }
        let logging = &mut self.logging;
        logging.max_file_mb = logging.max_file_mb.min(1024);
        if logging.max_file_lines != 0 {
            logging.max_file_lines = logging.max_file_lines.clamp(1000, 10_000_000);
        }
        if logging.max_total_mb != 0 {
            // Room for one full file at least.
            logging.max_total_mb = logging.max_total_mb.clamp(logging.max_file_mb, 1_000_000);
        }
        logging.keep_days = logging.keep_days.min(3650);
        let mut room = MAX_PACK_CHOICES;
        self.commands.packs.retain(|id, _| {
            let keep = room > 0 && is_plain_id(id);
            room -= usize::from(keep);
            keep
        });
        self.backup.keep = self.backup.keep.clamp(1, 365);
        if self
            .backup
            .dir
            .as_deref()
            .is_some_and(|d| d.trim().is_empty())
        {
            self.backup.dir = None;
        }
        if let Some(dir) = &self.sftp.default_local_dir {
            if dir.trim().is_empty() {
                self.sftp.default_local_dir = None;
            }
        }
        if let Some(bookmarks) = &mut self.sftp.bookmarks {
            let mut seen = HashSet::new();
            bookmarks.retain(|mark| {
                mark.path.starts_with('/') && mark.path.len() <= 4096 && seen.insert(mark.clone())
            });
            bookmarks.truncate(MAX_BOOKMARKS);
        }
        self
    }
}

/// Ids of themes and command packs are short snake_case names.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_partial_json_fall_back_to_defaults() {
        let empty: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, AppSettings::default());

        let partial: AppSettings =
            serde_json::from_str(r#"{"terminal":{"font_size":18},"future_section":{"x":1}}"#)
                .unwrap();
        assert_eq!(partial.terminal.font_size, 18);
        assert_eq!(partial.terminal.scrollback, 5000);
        assert!(!partial.terminal.copy_on_select);
        assert!(partial.terminal.highlight);
        assert_eq!(partial.terminal.paste_confirm, PasteConfirm::Always);
        assert!(partial.terminal.unsaved_warning);
        assert_eq!(partial.terminal.theme, "");
        assert!(partial.general.confirm_on_close);
        assert!(!partial.general.tab_show_protocol);
        assert!(partial.general.check_updates_on_startup);
        assert!(partial.general.startup_sound);
        assert!(partial.general.startup_animation);
        // Tells an update from a version without looks.
        assert_eq!(partial.general.look, None);
        assert_eq!(partial.general.advanced, None);
        assert!(!partial.general.team_lists);
        assert!(!partial.logging.ssh_auto_log);
        assert!(partial.logging.strip_ansi);
        assert!(!partial.logging.timestamps);
        assert!(!partial.backup.enabled);
        assert!(partial.security.ask_new_host_keys && partial.security.check_rdp_certificates);
        assert_eq!(partial.backup.keep, 10);
    }

    #[test]
    fn an_update_asks_about_new_servers() {
        // What every version up to 0.3.2 has stored.
        let old = r#"{"security":{"auto_lock_minutes":5,"confirm_new_host_keys":false}}"#;
        let old: AppSettings = serde_json::from_str(old).unwrap();
        assert_eq!(old.security.auto_lock_minutes, 5);
        assert!(old.security.ask_new_host_keys && old.security.check_rdp_certificates);
        // Switched off in this version, it stays off.
        let mut off = old;
        off.security.ask_new_host_keys = false;
        let json = serde_json::to_string(&off).unwrap();
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), off);
    }

    #[test]
    fn round_trips_and_normalizes() {
        let mut s = AppSettings::default();
        s.general.theme = "light".into();
        s.general.look = Some("neon_cabin".into());
        s.general.advanced = Some(false);
        s.general.team_lists = true;
        s.terminal.theme = "zenburn".into();
        s.sftp.overwrite = OverwritePolicy::Skip;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""theme":"light""#));
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), s);

        s.terminal.font_size = 200;
        s.terminal.scrollback = 1;
        s.terminal.font_family = "  ".into();
        s.sftp.default_local_dir = Some(String::new());
        let mark = |path: &str| FolderBookmark {
            host: None,
            path: path.into(),
        };
        s.sftp.bookmarks = Some(vec![mark("/srv"), mark("srv"), mark("/srv")]);
        s.backup.keep = 0;
        s.backup.dir = Some(" ".into());
        let n = s.normalized();
        assert_eq!(n.terminal.theme, "zenburn");
        assert_eq!(n.terminal.font_size, 32);
        assert_eq!(n.terminal.scrollback, 100);
        assert!(!n.terminal.font_family.is_empty());
        assert_eq!(n.sftp.default_local_dir, None);
        assert_eq!(n.sftp.bookmarks, Some(vec![mark("/srv")]));
        assert_eq!((n.backup.keep, n.backup.dir), (1, None));
    }

    #[test]
    fn theme_ids_are_kept_and_junk_falls_back() {
        // Ids stored by earlier versions, and ids only a newer UI knows.
        for id in [
            "system",
            "high_contrast",
            "gruvbox_dark",
            "some_future_theme",
        ] {
            let json = format!(r#"{{"general":{{"theme":"{id}"}},"terminal":{{"font_size":18}}}}"#);
            let s = serde_json::from_str::<AppSettings>(&json)
                .unwrap()
                .normalized();
            assert_eq!(s.general.theme, id);
            assert_eq!(s.terminal.font_size, 18);
        }
        for junk in ["", "a b", "../x"] {
            let mut s = AppSettings::default();
            s.general.theme = junk.into();
            s.general.look = Some(junk.into());
            s.terminal.theme = junk.into();
            let n = s.normalized();
            assert_eq!(n.general.look, None);
            assert_eq!(n.general.theme, DEFAULT_THEME);
            assert_eq!(n.terminal.theme, "");
        }
    }

    #[test]
    fn command_pack_choices_are_kept_and_junk_is_dropped() {
        let old: AppSettings = serde_json::from_str("{}").unwrap();
        assert!(old.commands.packs.is_empty());
        let json = r#"{"commands":{"packs":{"network":false,"arista":true,"future_pack":true}}}"#;
        let s = serde_json::from_str::<AppSettings>(json)
            .unwrap()
            .normalized();
        assert_eq!(s.commands.packs.len(), 3);
        assert_eq!(s.commands.packs.get("network"), Some(&false));

        let mut s = AppSettings::default();
        for i in 0..2_000 {
            s.commands.packs.insert(format!("pack{i}"), true);
        }
        s.commands.packs.insert("<b>".into(), true);
        s.commands.packs.insert("x".repeat(65), true);
        let n = s.normalized();
        assert_eq!(n.commands.packs.len(), 500);
        assert!(!n.commands.packs.contains_key("<b>"));
    }

    #[test]
    fn log_limits_are_kept_sensible() {
        let limits = |file, lines, total, days| {
            let mut s = AppSettings::default();
            s.logging.max_file_mb = file;
            s.logging.max_file_lines = lines;
            s.logging.max_total_mb = total;
            s.logging.keep_days = days;
            let l = s.normalized().logging;
            (l.max_file_mb, l.max_file_lines, l.max_total_mb, l.keep_days)
        };
        assert_eq!(limits(0, 0, 0, 0), (0, 0, 0, 0), "0 switches a limit off");
        assert_eq!(limits(5, 5000, 50, 7), (5, 5000, 50, 7));
        assert_eq!(limits(1, 1, 1, 1).1, 1000);
        let max = u32::MAX;
        assert_eq!(
            limits(max, max, max, max),
            (1024, 10_000_000, 1_000_000, 3650)
        );
        // Otherwise a file would be deleted as soon as it is full.
        assert_eq!(limits(100, 0, 20, 0).2, 100);
    }

    #[test]
    fn hosts_are_not_checked_by_themselves_unless_turned_on() {
        assert!(!AppSettings::default().general.host_check_auto);
        // The old default was on and is in every saved vault; it was no choice.
        let old = r#"{"general":{"host_status_auto":true,"host_status_interval_secs":30}}"#;
        let loaded: AppSettings = serde_json::from_str(old).unwrap();
        assert!(!loaded.general.host_check_auto);
        assert_eq!(loaded.general.host_status_interval_secs, 30);
        let on = r#"{"general":{"host_check_auto":true}}"#;
        let loaded: AppSettings = serde_json::from_str(on).unwrap();
        assert!(loaded.general.host_check_auto);
    }

    #[test]
    fn language_is_optional_and_normalized() {
        let s: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.general.language, None);
        let mut s = AppSettings::default();
        s.general.language = Some(" TR ".into());
        assert_eq!(s.normalized().general.language.as_deref(), Some("tr"));
        let mut s = AppSettings::default();
        s.general.language = Some("<script>".into());
        assert_eq!(s.normalized().general.language, None);
    }
}
