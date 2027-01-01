//! Services of a Linux server with systemd, and its journal, through the
//! server's own `systemctl` and `journalctl`.
//!
//! Nothing is installed there and no port is opened. Everybody may read the list;
//! for the rest the login user needs the right, or `sudo`.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::{ProtoSshError, Result};
use crate::log::AnsiStripper;
pub use crate::privileged::Access;
use crate::privileged::{sudo_refused, Ended};
use crate::ssh::SshSession;
use crate::sudo::quote;

/// Time for a question; login checks of `sudo` can take a while.
const ANSWER_LIMIT: Duration = Duration::from_secs(45);
/// systemd gives a service 90 seconds to end and 90 to start.
const ACT_LIMIT: Duration = Duration::from_secs(200);
/// A service that ends right after its start is seen only then.
const SETTLE: Duration = Duration::from_millis(1200);
/// Longest list that is read.
const MAX_LIST: usize = 4 * 1024 * 1024;
/// Most of the journal that is read at once.
const MAX_JOURNAL: usize = 12 * 1024 * 1024;
/// Most entries that can be asked for.
pub const MAX_ENTRIES: u32 = 5000;
/// Longest text of an entry that is kept.
const MAX_TEXT: usize = 16 * 1024;

const SUFFIX: &str = ".service";

/// Every service the server knows, templates left out, then what there is to
/// know of them. The list of units alone lacks those that do not run. Filtered
/// by `grep`: asked for a property it does not know, systemd 219 (CentOS 7)
/// leaves out all units but the first without a word.
const LIST_SCRIPT: &str = r#"set -f
n=$( { systemctl list-unit-files --type=service --no-legend --no-pager
systemctl list-units --type=service --all --no-legend --no-pager; } |
sed "s/^[^A-Za-z0-9_]*//" | cut -d" " -f1 | grep "[.]service$" | grep -v "@[.]service$" | sort -u)
[ -n "$n" ] || exit 1
systemctl show --no-pager $n | grep -E "^($1)=|^$""#;

const PROPERTIES: &str = "Id|Names|Description|LoadState|ActiveState|SubState|UnitFileState|\
    FragmentPath|MainPID|User|Result|ExecMainStatus|ActiveEnterTimestamp|MemoryCurrent|ExecStart|\
    RequiredBy|RequisiteOf|BoundBy|ConsistsOf|PropagatesStopTo|TriggeredBy";

/// Properties naming the units that are stopped together with one.
const STOPPED_WITH: [&str; 5] = [
    "RequiredBy",
    "RequisiteOf",
    "BoundBy",
    "ConsistsOf",
    "PropagatesStopTo",
];

/// Says on the error output whether the user sees only a part of the journal.
/// With `-o json` journalctl keeps that to itself.
const HINT: &str = "journalctl --no-pager -n 1 -o short >/dev/null";

/// Why a service or the journal could not be used as asked.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ServiceError {
    /// The server does not use systemd.
    #[error("this server does not use systemd")]
    NoSystemd,
    /// The login user may not do this.
    #[error("this user may not do this")]
    Denied,
    /// `sudo` does not help either.
    #[error("this user may not do this with sudo either")]
    SudoDenied,
    /// The SSH service would be stopped.
    #[error("the SSH service is not stopped from here")]
    Protected,
    /// The list is out of date.
    #[error("the services have changed meanwhile")]
    Changed,
    /// It was started, but does not run.
    #[error("the service does not stay running")]
    StartFailed,
    /// The server keeps no journal.
    #[error("there is no journal on this server")]
    NoJournal,
    /// Anything else, in the words of the server.
    #[error("{0}")]
    Other(String),
}

/// What a service does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Runs.
    Running,
    /// Has done its work and ended in order, which is all it should do.
    Done,
    /// Does not run.
    Stopped,
    /// Ended with an error.
    Failed,
    /// Ends again and again and is started again by systemd.
    Restarting,
    /// Is being started.
    Starting,
    /// Is being stopped.
    Stopping,
}

/// When a service starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// With the server.
    Automatic,
    /// Only by hand.
    Manual,
    /// When another unit needs it.
    Needed,
    /// Not at all.
    Masked,
}

/// What to do with a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

impl ServiceAction {
    /// As `systemctl` calls it.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}

/// A service of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Service {
    /// Name without `.service`.
    pub name: String,
    /// Description.
    pub title: String,
    /// What it does.
    pub state: State,
    /// When it starts; `None` if systemd does not say.
    pub start: Option<Start>,
    /// Comes with the operating system, as far as its name tells.
    pub system: bool,
    /// Stopping it would stop the SSH service, so that is refused.
    pub protected: bool,
    /// Process id; 0 is none.
    pub pid: u32,
    /// User it runs as; empty is root.
    pub user: String,
    /// File that describes it.
    pub file: String,
    /// Since when it has been running, as the server writes it.
    pub since: String,
    /// Memory in bytes.
    pub memory: Option<u64>,
    /// How the last run failed: systemd's word and the exit code.
    pub failure: Option<(String, i32)>,
    /// Running services that are stopped with it.
    pub dependents: Vec<String>,
    /// Sockets, timers and the like that may start it again.
    pub triggers: Vec<String>,
}

/// How bad an entry of the journal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Level {
    Critical,
    Error,
    Warning,
    Information,
}

/// What is asked of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LogQuery {
    /// Only entries of this service.
    pub service: Option<String>,
    /// Only entries at least this bad.
    pub least: Level,
    /// Only the last hours.
    pub hours: Option<u32>,
    /// How many, the newest.
    pub count: u32,
}

/// An entry of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    /// Milliseconds since 1970, UTC.
    pub time: u64,
    /// How bad it is.
    pub level: Level,
    /// Program that wrote it.
    pub source: String,
    /// The text.
    pub text: String,
}

/// Names of services that come with the usual distributions.
const SYSTEM: &str =
    "console-shell cryptdisks cryptdisks-early halt-local rc rcS accounts-daemon acpid anacron apparmor apport arp-ethers atd auditd autofs avahi-daemon \
    blk-availability bluetooth bolt chrony chronyd colord console-setup cpupower cron crond \
    debug-shell display-manager emergency finalrd firewalld fstrim gdm geoclue gpm gpu-manager \
    gssproxy haveged hwclock hwclock-save import-state ip6tables iptables irqbalance iscsi \
    iscsid iscsiuio issue-generator kbdsettings kdump kerneloops keyboard-setup kmod ldconfig \
    lightdm lm_sensors loadmodules logrotate low-memory-monitor lsmd lvmetad lvmlockd lvmpolld \
    mcelog mdadm mdmonitor messagebus microcode mlocate ModemManager multipath-tools \
    multipathd netconsole network networking nftables nis-domainname nscd ntp ntp-wait ntpd \
    ntpdate ntpsec oddjobd open-iscsi open-vm-tools pcscd polkit polkitd pollinate \
    power-profiles-daemon procps purge-kernels qemu-guest-agent quotaon rc-local rdisc realmd rescue \
    rng-tools rng-tools-debian rngd rpcbind rsyslog rtkit rtkit-daemon secureboot-db \
    setroubleshootd setvtrgb smartd smartmontools ssh sshd sudo switcheroo-control syslog \
    sysstat sysstat-collect sysstat-summary tcsd thermald tuned udisks2 ufw \
    unattended-upgrades unbound-anchor updatedb upower uuidd vgauth vgauthd vmtoolsd waagent walinuxagent \
    whoopsie wpa_supplicant x11-common";

/// Beginnings of such names, for families of services.
const SYSTEM_FAMILIES: &str =
    "abrt alsa- apport- apt- apt_ auth-rpcgss autovt@ btrfs- btrfsmaintenance- chrony- chronyd- \
    cloud-config cloud-final cloud-init console-getty container-getty@ cups dbus  display-manager dm-event dmraid dnf- \
    dnf5- dpkg- dracut- e2scrub fwupd getty google-guest google-osconfig google-oslogin google-shutdown google-startup grub grub2- hv- hypervfcopyd hypervkvpd \
    hypervvssd ifup@ ifupdown initrd- kmod- insights-client kdump- keyboard- lvm2- man-db mdadm- \
    mdcheck_ mdmon mlocate- modprobe@ motd- netplan- network-online networkd- NetworkManager \
    nfs-blkmap nfs-idmapd nfs-utils nfsdcld nm-cloud-setup nm-priv-helper nvmefc- nvmf- packagekit pam_namespace \
    plocate- plymouth rhel- rhsm rpc-gssd rpc-statd rpc-svcgssd rpmdb- selinux- serial-getty@ snapd ssh@ sshd- sshd@ \
    sssd system-update systemd- teamd@ ua- ubuntu- unbound-anchor update-motd update-notifier user-runtime-dir@ \
    user@ vgauth wicked wpa_supplicant xfs_scrub YaST2- yum-";

/// Whether the service comes with the operating system. A unit file written by
/// the administrator never does; of the rest the name has to be known, so a
/// service that is not known is shown rather than hidden.
fn is_system(name: &str, file: &str, loaded: bool) -> bool {
    let own = [
        "/etc/systemd/system/",
        "/usr/local/",
        "/opt/",
        "/home/",
        "/srv/",
    ];
    if loaded && own.iter().any(|dir| file.starts_with(dir)) {
        return false;
    }
    SYSTEM.split_whitespace().any(|known| known == name)
        || SYSTEM_FAMILIES
            .split_whitespace()
            .any(|start| name.starts_with(start))
}

/// Whether this is the SSH server, by its name or by the program it starts.
fn is_ssh(unit: &Unit<'_>) -> bool {
    let named = unit.words("Names").chain([unit.get("Id")]).any(|name| {
        let name = name.strip_suffix(SUFFIX).unwrap_or(name);
        let name = name.split('@').next().unwrap_or(name);
        matches!(
            name,
            "ssh" | "sshd" | "dropbear" | "openssh" | "openssh-server" | "tinysshd"
        )
    });
    named
        || unit.all("ExecStart").any(|start| {
            let path = start.split_once("path=").map_or("", |(_, rest)| rest);
            let path = path.split(" ;").next().unwrap_or_default().trim();
            matches!(
                path.rsplit('/').next(),
                Some("sshd" | "dropbear" | "tinysshd")
            )
        })
}

/// A unit as `systemctl show` writes it.
struct Unit<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Unit<'a> {
    fn all<'b>(&'b self, key: &'b str) -> impl Iterator<Item = &'a str> + 'b {
        self.0
            .iter()
            .filter(move |(k, _)| *k == key)
            .map(|(_, v)| *v)
    }

    /// Empty if it is not there: older versions lack some.
    fn get(&self, key: &str) -> &'a str {
        self.all(key).next().unwrap_or_default()
    }

    fn words<'b>(&'b self, key: &'b str) -> impl Iterator<Item = &'a str> + 'b {
        self.all(key).flat_map(str::split_whitespace)
    }
}

fn units(text: &str) -> Vec<Unit<'_>> {
    let mut units = vec![Unit(Vec::new())];
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            units.push(Unit(Vec::new()));
        } else if let (Some(unit), Some(field)) = (units.last_mut(), line.split_once('=')) {
            unit.0.push(field);
        }
    }
    units.retain(|unit| !unit.0.is_empty());
    units
}

fn state(unit: &Unit<'_>) -> State {
    match (unit.get("ActiveState"), unit.get("SubState")) {
        (_, "auto-restart" | "auto-restart-queued") => State::Restarting,
        ("active", "exited") => State::Done,
        ("active" | "reloading" | "refreshing", _) => State::Running,
        ("activating", _) => State::Starting,
        ("deactivating", _) => State::Stopping,
        ("failed", _) => State::Failed,
        _ => State::Stopped,
    }
}

fn start(unit: &Unit<'_>) -> Option<Start> {
    if unit.get("LoadState") == "masked" {
        return Some(Start::Masked);
    }
    match unit.get("UnitFileState") {
        "enabled" | "enabled-runtime" => Some(Start::Automatic),
        "disabled" => Some(Start::Manual),
        "static" | "indirect" => Some(Start::Needed),
        "masked" | "masked-runtime" => Some(Start::Masked),
        _ => None,
    }
}

/// Everything that is stopped together with `name`, also through others.
fn stopped_with<'a>(name: &'a str, direct: &HashMap<&'a str, Vec<&'a str>>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut open = vec![name];
    while let Some(next) = open.pop() {
        for other in direct.get(next).into_iter().flatten() {
            if *other != name && found.insert(*other) {
                open.push(other);
            }
        }
    }
    found
}

fn list(text: &str) -> Vec<Service> {
    let mut units = units(text);
    // The same unit comes once for each of its names.
    let mut seen = BTreeSet::new();
    units.retain(|unit| {
        unit.get("Id").ends_with(SUFFIX)
            && !matches!(unit.get("LoadState"), "not-found" | "")
            && seen.insert(unit.get("Id"))
    });
    let is_up = |unit: &Unit<'_>| !matches!(state(unit), State::Stopped | State::Failed);
    let up: BTreeSet<&str> = units
        .iter()
        .filter(|u| is_up(u))
        .map(|u| u.get("Id"))
        .collect();
    let ssh: BTreeSet<&str> = units
        .iter()
        .filter(|u| is_ssh(u))
        .map(|u| u.get("Id"))
        .collect();
    let direct: HashMap<&str, Vec<&str>> = units
        .iter()
        .map(|unit| {
            let others = STOPPED_WITH.iter().flat_map(|key| unit.words(key));
            (unit.get("Id"), others.collect())
        })
        .collect();
    let bare = |id: &str| id.strip_suffix(SUFFIX).unwrap_or(id).to_owned();
    units
        .iter()
        .map(|unit| {
            let id = unit.get("Id");
            let name = bare(id);
            let with = stopped_with(id, &direct);
            let file = unit.get("FragmentPath");
            let loaded = unit.get("LoadState") == "loaded";
            let (state, result) = (state(unit), unit.get("Result"));
            let down = matches!(state, State::Failed | State::Restarting | State::Stopped);
            Service {
                title: match unit.get("Description") {
                    "" => name.clone(),
                    text if text == id => name.clone(),
                    text => text.to_owned(),
                },
                state,
                start: start(unit),
                system: is_system(&name, file, loaded),
                protected: ssh.contains(id) || with.iter().any(|other| ssh.contains(other)),
                pid: unit.get("MainPID").parse().unwrap_or_default(),
                user: unit.get("User").to_owned(),
                file: file.to_owned(),
                since: if is_up(unit) {
                    unit.get("ActiveEnterTimestamp").to_owned()
                } else {
                    String::new()
                },
                // Without accounting it is the highest number there is.
                memory: unit
                    .get("MemoryCurrent")
                    .parse()
                    .ok()
                    .filter(|n| *n != u64::MAX),
                failure: (down && !matches!(result, "" | "success")).then(|| {
                    let code = unit.get("ExecMainStatus").parse().unwrap_or_default();
                    (result.to_owned(), code)
                }),
                dependents: with
                    .iter()
                    .filter(|other| up.contains(*other))
                    .map(|id| bare(id))
                    .collect(),
                triggers: unit.words("TriggeredBy").map(str::to_owned).collect(),
                name,
            }
        })
        .collect()
}

/// Name of the unit, for a command line. Nothing that could be an option.
fn unit_name(name: &str) -> Result<String> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b":_.\\@-".contains(&b);
    if name.is_empty() || name.len() > 250 || name.starts_with('-') || !name.bytes().all(allowed) {
        return Err(ProtoSshError::InvalidConfig("not the name of a service"));
    }
    Ok(quote(&format!("{name}{SUFFIX}")))
}

/// What a failed command means.
fn reason(message: &str, code: Option<u32>, access: &Access) -> ServiceError {
    let text = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let missing = code == Some(127) || has(&["not found", "no such file"]);
    let sudo = matches!(access, Access::Sudo(_));
    if sudo && (sudo_refused(&text) || missing && !has(&["systemctl", "journalctl", ".service"])) {
        ServiceError::SudoDenied
    } else if has(&[
        "interactive authentication required",
        "authentication is required",
        "access denied",
        "permission denied",
        "not authorized",
        "insufficient permissions",
        "not seeing messages from other users",
    ]) {
        if sudo {
            ServiceError::SudoDenied
        } else {
            ServiceError::Denied
        }
    } else if has(&[
        "not been booted with systemd",
        "failed to connect to bus",
        "failed to get d-bus connection",
        "failed to connect to system scope bus",
    ]) || missing && has(&["systemctl", "journalctl"]) && !text.contains(".service")
    {
        ServiceError::NoSystemd
    } else if text.trim().is_empty() {
        ServiceError::Other(format!("exit code {}", code.unwrap_or_default()))
    } else {
        ServiceError::Other(message.trim().to_owned())
    }
}

fn finished(ended: Ended, access: &Access) -> Result<String> {
    ended.finished(|message, code| reason(message, code, access).into())
}

fn journal_command(query: &LogQuery) -> Result<String> {
    let mut command = format!(
        "journalctl --no-pager -a -o json -n {}",
        query.count.clamp(1, MAX_ENTRIES)
    );
    if let Some(name) = &query.service {
        command += &format!(" -u {}", unit_name(name)?);
    }
    command += match query.least {
        Level::Critical => " -p 2",
        Level::Error => " -p 3",
        Level::Warning => " -p 4",
        Level::Information => "",
    };
    if let Some(hours) = query.hours {
        command += &format!(" --since=-{hours}h");
    }
    Ok(command)
}

/// A field of an entry. Text that is not UTF-8 comes as numbers, a field that
/// was given several times as a list.
fn field(value: Option<&serde_json::Value>) -> String {
    use serde_json::Value;
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) if items.iter().all(Value::is_u64) => {
            let bytes = items.iter().filter_map(Value::as_u64);
            let bytes: Vec<u8> = bytes.filter_map(|b| b.try_into().ok()).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
        Some(Value::Array(items)) => field(items.first()),
        _ => String::new(),
    }
}

/// Without colours and other commands for a terminal, and not endless.
fn plain(text: &str) -> String {
    let mut plain = text.to_owned();
    if text.contains('\u{1b}') {
        let mut strip = AnsiStripper::new();
        let mut bytes = strip.feed(text.as_bytes());
        bytes.extend(strip.finish());
        plain = String::from_utf8_lossy(&bytes).into_owned();
    }
    if plain.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT).rev().find(|at| plain.is_char_boundary(*at));
        plain.truncate(end.unwrap_or_default());
        plain.push('…');
    }
    plain.trim_end().to_owned()
}

fn entries(text: &str) -> Vec<LogEntry> {
    text.lines()
        .filter_map(|line| {
            let entry: serde_json::Value = serde_json::from_str(line).ok()?;
            let get = |key: &str| field(entry.get(key));
            let micros: u64 = get("__REALTIME_TIMESTAMP").parse().ok()?;
            let source = ["SYSLOG_IDENTIFIER", "_COMM", "_SYSTEMD_UNIT"];
            let source = source
                .iter()
                .map(|key| get(key))
                .find(|name| !name.is_empty());
            Some(LogEntry {
                time: micros / 1000,
                level: match get("PRIORITY").as_str() {
                    "0" | "1" | "2" => Level::Critical,
                    "3" => Level::Error,
                    "4" => Level::Warning,
                    _ => Level::Information,
                },
                source: source.unwrap_or_default(),
                text: plain(&get("MESSAGE")),
            })
        })
        .collect()
}

fn journal(ended: Ended, access: &Access) -> Result<Vec<LogEntry>> {
    let hint = ended.err.to_lowercase();
    // What is missing would look as if there was nothing.
    if hint.contains("insufficient permissions") || hint.contains("not seeing messages") {
        return Err(reason(&ended.err, ended.code, access).into());
    }
    if hint.contains("no journal files were found") {
        return Err(ServiceError::NoJournal.into());
    }
    // Some versions end with 1 when nothing was found.
    if ended.code == Some(1) && hint.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(entries(&finished(ended, access)?))
}

impl SshSession {
    /// All services of the server.
    pub async fn services(&self) -> Result<Vec<Service>> {
        let command = format!("sh -c {} sh {}", quote(LIST_SCRIPT), quote(PROPERTIES));
        let access = Access::Direct;
        let ended = self.run_as(&access, &command, ANSWER_LIMIT, MAX_LIST);
        Ok(list(&finished(ended.await?, &access)?))
    }

    /// Start, stop or restart a service. The person has agreed, also that the
    /// services `agreed` are stopped with it.
    pub async fn service_act(
        &self,
        access: &Access,
        name: &str,
        action: ServiceAction,
        agreed: &[String],
    ) -> Result<()> {
        let unit = unit_name(name)?;
        let services = self.services().await?;
        may_act(&services, name, action, agreed)?;
        let command = format!("systemctl {} {unit}", action.verb());
        let ended = self.run_as(access, &command, ACT_LIMIT, MAX_LIST).await?;
        finished(ended, access)?;
        if action == ServiceAction::Stop {
            return Ok(());
        }
        tokio::time::sleep(SETTLE).await;
        let command = format!("systemctl show --no-pager -p ActiveState,SubState {unit}");
        let direct = Access::Direct;
        let ended = self.run_as(&direct, &command, ANSWER_LIMIT, MAX_LIST);
        let text = finished(ended.await?, &direct)?;
        let now = units(&text).first().map(state);
        if matches!(now, Some(State::Failed | State::Restarting)) {
            return Err(ServiceError::StartFailed.into());
        }
        Ok(())
    }

    /// The newest entries of the journal, oldest first. Read as the login user
    /// where that is enough.
    pub async fn journal(&self, access: &Access, query: &LogQuery) -> Result<Vec<LogEntry>> {
        let command = journal_command(query)?;
        let direct = Access::Direct;
        let asked = format!("sh -c {}", quote(&format!("{HINT}; exec {command}")));
        let ended = self.run_as(&direct, &asked, ANSWER_LIMIT, MAX_JOURNAL);
        let found = journal(ended.await?, &direct);
        let denied = matches!(found, Err(ProtoSshError::Service(ServiceError::Denied)));
        if !denied || matches!(access, Access::Direct) {
            return found;
        }
        let ended = self.run_as(access, &command, ANSWER_LIMIT, MAX_JOURNAL);
        journal(ended.await?, access)
    }
}

/// Whether the services are still as the person saw them, and SSH stays.
fn may_act(
    services: &[Service],
    name: &str,
    action: ServiceAction,
    agreed: &[String],
) -> std::result::Result<(), ServiceError> {
    let service = services.iter().find(|service| service.name == name);
    let service = service.ok_or(ServiceError::Changed)?;
    if action == ServiceAction::Start {
        return Ok(());
    }
    if service.protected {
        return Err(ServiceError::Protected);
    }
    if service
        .dependents
        .iter()
        .any(|other| !agreed.contains(other))
    {
        return Err(ServiceError::Changed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: &str = "Id=app.service\nNames=app.service\nDescription=Our app\nLoadState=loaded\n\
ActiveState=active\nSubState=running\nUnitFileState=enabled\nFragmentPath=/etc/systemd/system/app.service\n\
MainPID=42\nUser=app\nResult=success\nExecMainStatus=0\nActiveEnterTimestamp=Fri 2027-01-01 10:00:00 UTC\n\
MemoryCurrent=18446744073709551615\nExecStart={ path=/opt/app/run ; argv[]=/opt/app/run --token geheim ; }\n\
RequiredBy=worker.service multi-user.target\nTriggeredBy=app.socket\n\
\n\
Id=worker.service\nDescription=worker.service\nLoadState=loaded\nActiveState=active\nSubState=running\n\
FragmentPath=/usr/lib/systemd/system/worker.service\nMemoryCurrent=[not set]\nBoundBy=app.service off.service\n\
\n\
Id=off.service\nLoadState=loaded\nActiveState=failed\nSubState=failed\nResult=exit-code\nExecMainStatus=3\n\
\n\
Id=ssh.service\nNames=ssh.service sshd.service\nLoadState=loaded\nActiveState=active\nSubState=running\n\
FragmentPath=/usr/lib/systemd/system/ssh.service\nRequisiteOf=\n\
\n\
Id=ssh.service\nNames=ssh.service sshd.service\nLoadState=loaded\nActiveState=active\nSubState=running\n\
\n\
Id=base.service\nLoadState=loaded\nActiveState=active\nSubState=exited\nRequiredBy=ssh.service\n\
\n\
Id=admin-door.service\nLoadState=loaded\nActiveState=active\nSubState=running\n\
FragmentPath=/etc/systemd/system/admin-door.service\nExecStart={ path=/usr/sbin/sshd ; argv[]=/usr/sbin/sshd -D ; }\n\
\n\
Id=gone.service\nLoadState=not-found\nActiveState=inactive\nSubState=dead\n";

    fn named<'a>(list: &'a [Service], name: &str) -> &'a Service {
        list.iter().find(|s| s.name == name).unwrap()
    }

    #[test]
    fn what_systemctl_shows_is_understood() {
        let found = list(SHOWN);
        let names: Vec<_> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["app", "worker", "off", "ssh", "base", "admin-door"]);
        let app = named(&found, "app");
        assert_eq!(
            (app.title.as_str(), app.state, app.pid),
            ("Our app", State::Running, 42)
        );
        assert_eq!((app.start, app.memory), (Some(Start::Automatic), None));
        assert_eq!(app.triggers, ["app.socket"]);
        assert!(!format!("{app:?}").contains("geheim"));
        let off = named(&found, "off");
        assert_eq!(
            (off.state, off.failure.clone()),
            (State::Failed, Some(("exit-code".into(), 3)))
        );
        assert_eq!(named(&found, "worker").title, "worker");
        assert_eq!(named(&found, "base").state, State::Done);
    }

    #[test]
    fn only_running_ones_are_stopped_with_a_service() {
        let found = list(SHOWN);
        assert_eq!(named(&found, "app").dependents, ["worker"]);
        // A circle ends.
        assert_eq!(named(&found, "worker").dependents, ["app"]);
    }

    #[test]
    fn nothing_that_stops_ssh_is_stopped() {
        let found = list(SHOWN);
        for (name, kept) in [
            ("ssh", true),
            ("base", true),
            ("admin-door", true),
            ("app", false),
        ] {
            assert_eq!(named(&found, name).protected, kept, "{name}");
        }
        let may = |name, action, agreed: &[&str]| {
            let agreed: Vec<_> = agreed.iter().map(|s| s.to_string()).collect();
            may_act(&found, name, action, &agreed)
        };
        use ServiceAction as A;
        assert_eq!(may("ssh", A::Stop, &[]), Err(ServiceError::Protected));
        assert_eq!(
            may("base", A::Restart, &["ssh"]),
            Err(ServiceError::Protected)
        );
        assert_eq!(may("ssh", A::Start, &[]), Ok(()));
        assert_eq!(may("app", A::Stop, &[]), Err(ServiceError::Changed));
        assert_eq!(may("app", A::Stop, &["worker"]), Ok(()));
        assert_eq!(may("gone", A::Start, &[]), Err(ServiceError::Changed));
    }

    #[test]
    fn services_of_the_system_are_known_by_name() {
        let lib = "/usr/lib/systemd/system/x.service";
        for name in [
            "systemd-journald",
            "cron",
            "ssh",
            "getty@tty1",
            "NetworkManager-wait-online",
            "power-profiles-daemon",
            "unattended-upgrades",
        ] {
            assert!(is_system(name, lib, true), "{name}");
        }
        for name in [
            "nginx",
            "postgresql@16-main",
            "docker",
            "zabbix-agent2",
            "dev-api",
            "cloud-sync",
            "rpc-server",
        ] {
            assert!(!is_system(name, lib, true), "{name}");
        }
        assert!(!is_system("cron", "/etc/systemd/system/cron.service", true));
        assert!(is_system("cron", "/etc/systemd/system/cron.service", false));
    }

    #[test]
    fn names_cannot_become_commands() {
        assert_eq!(unit_name(r"a\x2db@1").unwrap(), r"'a\x2db@1.service'");
        for name in ["", "-H evil", "a b", "a;reboot", "a'b", "a\nb", "a/b"] {
            assert!(unit_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn failures_are_told_apart() {
        let sudo = Access::Sudo(None);
        let direct = |text: &str, code| reason(text, Some(code), &Access::Direct);
        for text in [
            "Failed to restart app.service: Interactive authentication required.",
            "Failed to restart app.service: Access denied",
        ] {
            assert_eq!(direct(text, 1), ServiceError::Denied);
        }
        for text in [
            "System has not been booted with systemd as init system (PID 1). Can't operate.",
            "sh: 1: systemctl: not found",
            "env: 'journalctl': No such file or directory",
        ] {
            assert_eq!(direct(text, 1), ServiceError::NoSystemd);
        }
        assert_eq!(
            reason("oper is not in the sudoers file.", Some(1), &sudo),
            ServiceError::SudoDenied
        );
        assert_eq!(
            reason("env: 'sudo': No such file or directory", Some(127), &sudo),
            ServiceError::SudoDenied
        );
        let other = "Failed to start app.service: Unit app.service not found.";
        assert_eq!(direct(other, 5), ServiceError::Other(other.into()));
        assert_eq!(
            reason(other, Some(5), &sudo),
            ServiceError::Other(other.into())
        );
    }

    #[test]
    fn the_question_to_the_journal() {
        let mut query = LogQuery {
            service: Some("app".into()),
            least: Level::Information,
            hours: None,
            count: 9_999_999,
        };
        let command = |query: &LogQuery| journal_command(query).unwrap();
        assert_eq!(
            command(&query),
            "journalctl --no-pager -a -o json -n 5000 -u 'app.service'"
        );
        query = LogQuery {
            service: None,
            least: Level::Warning,
            hours: Some(24),
            count: 200,
        };
        assert_eq!(
            command(&query),
            "journalctl --no-pager -a -o json -n 200 -p 4 --since=-24h"
        );
        query.service = Some("x; reboot".into());
        assert!(journal_command(&query).is_err());
    }

    #[test]
    fn entries_of_the_journal() {
        let text = concat!(
            r#"{"__REALTIME_TIMESTAMP":"1798800000123456","PRIORITY":"3","SYSLOG_IDENTIFIER":"app","MESSAGE":"\u001b[31mbroken\u001b[0m"}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"1798800001000000","_COMM":"app","MESSAGE":[104,105,255]}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"1798800002000000","MESSAGE":null}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"17988000"#,
        );
        let found = entries(text);
        assert_eq!(found.len(), 3);
        assert_eq!(
            (found[0].time, found[0].level),
            (1_798_800_000_123, Level::Error)
        );
        assert_eq!(found[0].text, "broken");
        assert_eq!(
            (found[1].source.as_str(), found[1].text.as_str()),
            ("app", "hi\u{fffd}")
        );
        assert_eq!(found[2].text, "");
    }

    #[test]
    fn a_journal_that_hides_something_is_not_empty() {
        let ended = |code, err: &str| Ended {
            code: Some(code),
            out: Vec::new(),
            err: err.into(),
        };
        let hint = "Hint: You are currently not seeing messages from other users and the system.";
        let asked = |ended| journal(ended, &Access::Direct);
        let is = |found: Result<Vec<LogEntry>>, want| matches!(found, Err(ProtoSshError::Service(err)) if err == want);
        assert!(is(asked(ended(0, hint)), ServiceError::Denied));
        assert!(is(
            asked(ended(
                1,
                "No journal files were opened due to insufficient permissions."
            )),
            ServiceError::Denied
        ));
        assert!(is(
            asked(ended(0, "No journal files were found.")),
            ServiceError::NoJournal
        ));
        assert_eq!(asked(ended(1, "")).unwrap(), []);
    }
}
