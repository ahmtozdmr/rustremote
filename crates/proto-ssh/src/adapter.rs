//! Tells which network adapter of this computer leads to a host.
//!
//! The answer comes from the routing table of the operating system. Nothing is
//! sent to the host; only a name has to be looked up.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// Time to find the address of a name.
const NAME_WAIT: Duration = Duration::from_secs(4);

/// What an adapter is, as far as the system tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    /// A network card with a cable.
    Wired,
    /// Wi-Fi.
    Wifi,
    /// Mobile data.
    Mobile,
    /// The adapter of a VPN program.
    Vpn,
    /// Virtual or unknown.
    Other,
}

/// The adapter that leads to a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// What it is.
    pub kind: AdapterKind,
    /// Its name in the settings of the system, such as "Ethernet 2".
    pub name: String,
    /// The device behind it; empty when the system does not name one.
    pub description: String,
    /// The address of this computer in that network.
    pub address: IpAddr,
}

/// The way from this computer to a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Through this adapter.
    Adapter(Adapter),
    /// The host is this computer.
    ThisComputer,
    /// No adapter leads there.
    NoRoute,
    /// The host name has no address.
    NameNotFound,
}

/// Find the adapter for connections to `host`, a name or an address without brackets.
pub async fn way_to(host: &str) -> Way {
    // Windows would take an empty name for this computer.
    if host.is_empty() {
        return Way::NameNotFound;
    }
    // The port plays no part in it.
    let found = tokio::time::timeout(NAME_WAIT, tokio::net::lookup_host((host, 0))).await;
    let Ok(Ok(found)) = found else {
        return Way::NameNotFound;
    };
    let mut way = Way::NameNotFound;
    for addr in found {
        way = if addr.ip().is_loopback() {
            Way::ThisComputer
        } else {
            system_way(addr)
        };
        // Connections try the addresses in this order, too.
        if way != Way::NoRoute {
            break;
        }
    }
    way
}

/// VPN programs whose adapter says it is an ordinary network card.
#[cfg(any(windows, test))]
fn sounds_like_vpn(description: &str) -> bool {
    const NAMES: [&str; 21] = [
        "vpn",
        "tap-windows",
        "tap-win32",
        "wintun",
        "wireguard",
        "openvpn",
        "anyconnect",
        "cisco secure client",
        "fortinet",
        "pangp",
        "globalprotect",
        "check point",
        "juniper networks virtual",
        "pulse secure",
        "sonicwall",
        "sophos",
        "zscaler",
        "tailscale",
        "zerotier",
        "cloudflare warp",
        "f5 networks",
    ];
    let description = description.to_lowercase();
    NAMES.iter().any(|name| description.contains(name))
}

/// Kind of a Windows adapter by its interface type (IANA `ifType`).
#[cfg(any(windows, test))]
fn windows_kind(if_type: u32, hardware: bool, description: &str) -> AdapterKind {
    const ETHERNET: u32 = 6;
    const PPP: u32 = 23;
    const PROPRIETARY_VIRTUAL: u32 = 53;
    const WIFI: u32 = 71;
    const TUNNEL: u32 = 131;
    const MOBILE: [u32; 2] = [243, 244];

    let old_ipv6_tunnel = ["teredo", "isatap", "6to4"]
        .iter()
        .any(|name| description.to_lowercase().contains(name));
    match if_type {
        _ if old_ipv6_tunnel => AdapterKind::Other,
        _ if sounds_like_vpn(description) => AdapterKind::Vpn,
        WIFI => AdapterKind::Wifi,
        PPP | PROPRIETARY_VIRTUAL | TUNNEL => AdapterKind::Vpn,
        kind if MOBILE.contains(&kind) => AdapterKind::Mobile,
        ETHERNET if hardware => AdapterKind::Wired,
        _ => AdapterKind::Other,
    }
}

#[cfg(windows)]
fn system_way(to: SocketAddr) -> Way {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetBestRoute2, GetIfEntry2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2, MIB_IPFORWARD_ROW2,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_INET};

    let to = SOCKADDR_INET::from(to);
    let mut route = MIB_IPFORWARD_ROW2::default();
    let mut from = SOCKADDR_INET::default();
    // SAFETY: all pointers are to values that outlive the synchronous call.
    let found = unsafe { GetBestRoute2(None, 0, None, &to, 0, &mut route, &mut from) };
    if found.is_err() {
        return Way::NoRoute;
    }
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: route.InterfaceLuid,
        InterfaceIndex: route.InterfaceIndex,
        ..Default::default()
    };
    // SAFETY: `row` is a valid row that says which adapter is meant.
    if unsafe { GetIfEntry2(&mut row) }.is_err() {
        return Way::NoRoute;
    }
    if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
        return Way::ThisComputer;
    }
    // SAFETY: the family says which address the union holds; without an answer
    // it is zero, and an IPv4 address of zeros is valid.
    let address: IpAddr = unsafe {
        if from.si_family == AF_INET {
            std::net::Ipv4Addr::from(from.Ipv4.sin_addr).into()
        } else {
            std::net::Ipv6Addr::from(from.Ipv6.sin6_addr).into()
        }
    };
    let text = |wide: &[u16]| {
        let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end])
    };
    let description = text(&row.Description);
    // Bit 0 is `HardwareInterface`.
    let hardware = row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
    Way::Adapter(Adapter {
        kind: windows_kind(row.Type, hardware, &description),
        name: text(&row.Alias),
        description,
        address,
    })
}

#[cfg(unix)]
fn system_way(to: SocketAddr) -> Way {
    let Some(address) = own_address(to) else {
        return Way::NoRoute;
    };
    if address == to.ip() {
        return Way::ThisComputer;
    }
    let Some(name) = interface_with(address) else {
        return Way::NoRoute;
    };
    #[cfg(target_os = "macos")]
    let (kind, name, description) = macos_adapter(name);
    #[cfg(not(target_os = "macos"))]
    let (kind, description) = (
        linux_kind(&std::path::Path::new("/sys/class/net").join(&name)),
        String::new(),
    );
    Way::Adapter(Adapter {
        kind,
        name,
        description,
        address,
    })
}

/// The own address the system would use. Connecting a UDP socket only picks the
/// route, it sends nothing.
#[cfg(unix)]
fn own_address(to: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = match to {
        SocketAddr::V4(_) => std::net::Ipv4Addr::UNSPECIFIED.into(),
        SocketAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
    };
    let socket = std::net::UdpSocket::bind((any, 0)).ok()?;
    let mut to = to;
    to.set_port(9);
    socket.connect(to).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// Name of the interface that has the address.
#[cfg(unix)]
fn interface_with(address: IpAddr) -> Option<String> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `list` receives the head of a list, which is freed below.
    if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut at = list;
    while !at.is_null() && found.is_none() {
        // SAFETY: every entry of the list is valid until it is freed; an address
        // is null or has the type its family says.
        unsafe {
            let entry = &*at;
            if socket_ip(entry.ifa_addr) == Some(address) {
                let name = std::ffi::CStr::from_ptr(entry.ifa_name);
                found = Some(name.to_string_lossy().into_owned());
            }
            at = entry.ifa_next;
        }
    }
    // SAFETY: `list` comes from `getifaddrs` and is not used any more.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// # Safety
/// `addr` is null or points to a socket address of the type its family says.
#[cfg(unix)]
unsafe fn socket_ip(addr: *const libc::sockaddr) -> Option<IpAddr> {
    if addr.is_null() {
        return None;
    }
    // SAFETY: see above.
    unsafe {
        match i32::from((*addr).sa_family) {
            libc::AF_INET => {
                let v4 = addr.cast::<libc::sockaddr_in>().read_unaligned();
                Some(IpAddr::from(v4.sin_addr.s_addr.to_ne_bytes()))
            }
            libc::AF_INET6 => {
                let v6 = addr.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(IpAddr::from(v6.sin6_addr.s6_addr))
            }
            _ => None,
        }
    }
}

/// Kind of an interface by its folder below `/sys/class/net`.
#[cfg(all(unix, not(target_os = "macos")))]
fn linux_kind(dir: &std::path::Path) -> AdapterKind {
    // Link types without a hardware address (tun, WireGuard) and PPP.
    const PPP: &str = "512";
    const NONE: &str = "65534";

    let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    let of_type = |name: &str| {
        let wanted = format!("DEVTYPE={name}");
        read("uevent").lines().any(|line| line == wanted)
    };
    if dir.join("wireless").exists() || of_type("wlan") {
        AdapterKind::Wifi
    } else if of_type("wwan") {
        AdapterKind::Mobile
    } else if dir.join("tun_flags").exists() || [PPP, NONE].contains(&read("type").trim()) {
        AdapterKind::Vpn
    } else if dir.join("device").exists() {
        AdapterKind::Wired
    } else {
        AdapterKind::Other
    }
}

/// Kind, name and device of an interface, such as "Wi-Fi" and `en0`. The adapters
/// of VPN programs are not in the settings of the system, only their device is known.
#[cfg(target_os = "macos")]
fn macos_adapter(device: String) -> (AdapterKind, String, String) {
    use system_configuration::network_configuration::{get_interfaces, SCNetworkInterfaceType};

    for interface in get_interfaces().iter() {
        if interface
            .bsd_name()
            .is_none_or(|name| name != device.as_str())
        {
            continue;
        }
        let kind = match interface.interface_type() {
            Some(SCNetworkInterfaceType::IEEE80211) => AdapterKind::Wifi,
            Some(SCNetworkInterfaceType::Ethernet) => AdapterKind::Wired,
            Some(SCNetworkInterfaceType::WWAN | SCNetworkInterfaceType::Modem) => {
                AdapterKind::Mobile
            }
            _ => macos_kind(&device),
        };
        let name = interface.display_name().map(|name| name.to_string());
        return (kind, name.unwrap_or_else(|| device.clone()), device);
    }
    (macos_kind(&device), device, String::new())
}

/// Kind of an interface that macOS does not describe, by its device.
#[cfg(any(target_os = "macos", test))]
fn macos_kind(device: &str) -> AdapterKind {
    let vpn = ["utun", "ipsec", "ppp", "tun", "tap"];
    if vpn.iter().any(|start| device.starts_with(start)) {
        AdapterKind::Vpn
    } else {
        AdapterKind::Other
    }
}

#[cfg(not(any(windows, unix)))]
fn system_way(_to: SocketAddr) -> Way {
    Way::NoRoute
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_adapters_are_told_apart() {
        use AdapterKind::{Mobile, Other, Vpn, Wifi, Wired};
        for (if_type, hardware, description, kind) in [
            (6, true, "Intel(R) Ethernet Connection (7) I219-LM", Wired),
            (71, true, "Intel(R) Wi-Fi 6 AX201 160MHz", Wifi),
            (243, true, "Quectel Mobile Broadband", Mobile),
            (53, false, "WireGuard Tunnel", Vpn),
            (23, false, "Office", Vpn),
            // These say they are network cards.
            (6, false, "TAP-Windows Adapter V9", Vpn),
            (6, false, "Fortinet SSL VPN Virtual Ethernet Adapter", Vpn),
            (6, false, "PANGP Virtual Ethernet Adapter", Vpn),
            (6, false, "Hyper-V Virtual Ethernet Adapter", Other),
            (131, false, "Microsoft Teredo Tunneling Adapter", Other),
        ] {
            assert_eq!(
                windows_kind(if_type, hardware, description),
                kind,
                "{description}"
            );
        }
    }

    #[test]
    fn devices_of_macos_are_told_apart() {
        for device in ["utun4", "ipsec0", "ppp0"] {
            assert_eq!(macos_kind(device), AdapterKind::Vpn);
        }
        for device in ["bridge100", "awdl0"] {
            assert_eq!(macos_kind(device), AdapterKind::Other);
        }
    }

    #[tokio::test]
    async fn this_computer_and_no_name() {
        assert_eq!(way_to("127.0.0.1").await, Way::ThisComputer);
        assert_eq!(way_to("").await, Way::NameNotFound);
        assert_eq!(way_to("no-such-host.invalid").await, Way::NameNotFound);
    }

    /// Asks the real system; a computer without a network has no route.
    #[tokio::test]
    async fn a_host_outside() {
        match way_to("192.0.2.1").await {
            Way::Adapter(adapter) => {
                assert!(!adapter.name.is_empty());
                assert!(!adapter.address.is_unspecified() && !adapter.address.is_loopback());
            }
            way => assert_eq!(way, Way::NoRoute),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_interfaces_are_told_apart() {
        let root = std::env::temp_dir().join(format!("rr-adapter-{}", uuid::Uuid::new_v4()));
        let make = |name: &str, files: &[(&str, &str)]| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                std::fs::write(dir.join(file), text).unwrap();
            }
            linux_kind(&dir)
        };
        let card = [("type", "1\n"), ("device", "")];
        assert_eq!(make("eth0", &card), AdapterKind::Wired);
        let wlan = [
            ("type", "1\n"),
            ("device", ""),
            ("uevent", "DEVTYPE=wlan\n"),
        ];
        assert_eq!(make("wlan0", &wlan), AdapterKind::Wifi);
        assert_eq!(make("wg0", &[("type", "65534\n")]), AdapterKind::Vpn);
        assert_eq!(make("ppp0", &[("type", "512\n")]), AdapterKind::Vpn);
        let tap = [("type", "1\n"), ("tun_flags", "0x1002\n")];
        assert_eq!(make("tap0", &tap), AdapterKind::Vpn);
        assert_eq!(make("br0", &[("type", "1\n")]), AdapterKind::Other);
        std::fs::remove_dir_all(root).unwrap();
    }
}
