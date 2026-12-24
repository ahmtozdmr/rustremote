# Changelog

The text of every GitHub release comes from this file, see [docs/releasing.md](docs/releasing.md). Newest version first. Texts of versions before 0.2.4 are on the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page.

## 0.3.0

### Before you update
- Save a backup first (Settings > Backup).
- There is one installer now, the setup.exe in English and Turkish. The MSI files are gone. The setup file installs over the old version, removes an MSI installation by itself (Windows asks for the permission of an administrator once) and keeps the vault and the settings. It installs for the current user only; if several people use the computer, each of them installs it.
- Going back to 0.2.5 works, but as soon as 0.2.5 saves the connection tree, serial hosts turn into Telnet hosts, and the choice of a management page and of the RDP sound is lost. When 0.2.5 saves its settings, the look, the questions before pasting and closing, and the time on every log line go back to their defaults.

### What's new: look and tabs
- Five looks under Settings > Theme and look: Classic, Plain, Neon, Cabin and Neon cabin, each with every colour theme. Your look stays Classic until you choose another; new installations start with Neon. All but Classic have a start page with your last hosts and the state of all hosts.
- Two SSH terminals side by side or one above the other. Ctrl+Shift+E goes to the other one.
- An SSH tab in its own window, for example on a second monitor. The connection and the running program go on.
- Workspaces: save the open tabs under a name and open them together later, with split terminals and SFTP panels.
- Tags for hosts and folders, and smart folders that show the hosts matching a rule such as `ssh + #proxmox`.
- An SSH tab keeps its output when it is reconnected.
- The neon sign at startup can be turned off, not only its sound.

### What's new: connections and files
- Shorter right-click menus: what you need every day comes first, the rest is under Tools and Name, colour, tags, type.
- Serial ports: the console cable of a switch in a terminal tab, with BREAK, colours and the command vault.
- SSH login with the keys of an agent (OpenSSH agent of Windows or Pageant). The status bar shows whether the key exchange is post-quantum.
- SFTP: select several items, download whole folders, show your own computer or another server in a second pane, copy from server to server, and save in the editor with sudo.
- The built-in RDP client plays the sound of the remote computer.
- Management pages: right-click an SSH host to open its Proxmox, iDRAC/iLO, ESXi, Nutanix, FortiGate or Palo Alto page in a tab.
- External tools: your own programs, such as WinBox or Wireshark, in the right-click menu of a host.
- Proxmox import: nodes, virtual machines and containers. You see what is new or changed and pick what to take over.

### What's new: working with many devices
- A command on several hosts without opening tabs. You confirm the list first; the table puts equal outputs together.
- Configuration backup of Huawei, Juniper, Cisco, FortiGate and Palo Alto devices, encrypted, with the changed lines. The backups can be searched and checked against simple rules.
- Before and after a change: reads the state of a device twice and shows only the differences.
- Device inventory with model, serial number, software version and uptime.
- The menus offer the network tools only for switches and firewalls. The app recognises them by name, tag, folder or at the first connection; for others choose the type of a host or folder with a right-click > Name, colour, tags, type > Device type.
- "Where is this device plugged in?" finds the switch, port and VLAN of an IP or MAC address. A panel beside the terminal lists ports and neighbours.
- Ask a FortiGate, Palo Alto or Juniper SRX which rule applies to a connection, and capture packets on a FortiGate for Wireshark.
- Pasting several lines asks first and can send them line by line, stopping at an error or a question of the device.
- A countdown in the status bar for `commit confirmed` and similar commands, and a warning when a change on a device was not saved.
- Ping: right-click a host, a folder or a selection, and add or remove hosts in the open window, also addresses that are not saved. It shows loss, response time and outages, and tells you when a host is back. The size can be set and splitting forbidden (DF), to find MTU problems.
- Configurations from a template and an Excel or CSV table, a temporary TFTP server for one address, an IP calculator, and the maker of a selected MAC address.
- 584 ready-made commands for 34 device types that only read, switched on or off by type. Command groups can be passed on as a file.
- Session logs inside the app, with a search in all of them and, if you like, the time on every line.

### What's new: teams
- Team lists: a shared host list in a synced SharePoint library, a network folder or on an SFTP server, encrypted and signed. Administrators change it, others can propose changes. Passwords of devices can be shared with chosen members; the program does not show them to those members.

### Fixes
- When a device closes the connection before the login, the app now says so and names the usual reasons: too many open sessions, or an access list.
- With the automatic lock on, the app locked in the middle of the work in an Embedded Windows RDP or web page tab, and cut off a running file transfer.

### Security
- Every automatic backup is opened again after it is written. One that does not open never replaces an older one.
- Device configurations, inventories and templates are stored encrypted in the vault.
- No independent audit has looked at the encryption of team lists. Read [how it works and its limits](https://github.com/ahmtozdmr/rustremote/blob/main/docs/team-list.md) before you put real passwords into one.

### Good to know
- The tools for network devices were tried with simulated devices. On real hardware only the configuration backup was tried so far, on one Huawei switch. They show their commands before they send them. Try them on a test device first and please report what does not fit.
- Configuration backup, and managing a team list or using its shared passwords, need a master password; they do not work in passwordless mode.
- The app now updates itself: it shows what is new, downloads the new version while you work, checks it and asks before it closes. The installed and the portable copy get it from GitHub, the Microsoft Store copy from the Store. This works from the version after 0.3.0 on; 0.3.0 itself has to be installed by hand once.
- Team lists and the device configurations of their hosts are not part of a vault backup. After restoring one, join again with the invitation.

## 0.2.5

### Before you update
- Save a backup first (Settings > Backup).
- Going back to 0.2.4 works, but it drops the new colours of folders and hosts as soon as it saves the connection tree.

### What's new
- Text editor for files on the server: right-click a file in the SFTP panel and choose Edit. Line numbers, find and replace, Ctrl+S, LF or CRLF line endings. If the file changed on the server in the meantime, you are asked before anything is overwritten.
- Upload whole folders: drag a folder from File Explorer into the SFTP panel, subfolders included. Files that already exist are asked about once, and one bad file does not stop the rest.
- Colours for folders and hosts: right-click and choose Colour. Hosts take the colour of their folder and show it on their tabs.
- Sort tabs by dragging them within their group.
- The SFTP button moved from the tab to the bottom right of the window. Ctrl+Shift+S and the tab's right-click menu open the panel as well. The session log is switched on and off in the same menu, and a small red icon on the tab shows that it is running.
- Faster and more reliable online check for all saved hosts. The dots now say why a host is not reachable: amber means the device is on but its service does not answer, red means no reply or an unknown name. A closed folder shows how many of its hosts are online.
- When you change the default login, RustRemote lists the hosts and folders that store the old password themselves and updates those you tick.
- Export a single folder with its subfolders, as CSV or encrypted backup.
- One RustRemote at a time: starting it again brings the open window to the front. Can be turned off under Settings > General.
- When the built-in RDP client cannot connect to an old server and you open the host with Embedded Windows RDP, the app keeps using that for this host.
- The status bar shows the latency right beside the host.
- The neon sign at startup has a quiet lamp sound. Settings > General turns it off.
- Settings > About links to the source code and the release notes.

### Fixes
- An Embedded Windows RDP tab turned black while a menu was open. The picture now stays visible.
- A failed SFTP transfer could not be removed from the list.
- An upload showed "0 B" until its first megabyte had arrived.
- After restoring a backup into a vault with other default logins, some hosts could use the wrong login.

### Security
- Updated SSH and SQLite libraries. They close the known vulnerabilities reported for the versions used in 0.2.4.

### Good to know
- Very old switches whose RSA host key is shorter than 1024 bits are now refused. Create a new, longer key on the switch.
- The online check connects to every saved host, not only to the visible ones, and pings those that do not answer. Settings > General turns it off.
- The share menu (C$, D$ and others) no longer appears on SSH hosts. It stays on RDP, VNC and web hosts.
- The editor opens UTF-8 text files of up to 2 MB and cannot save with sudo.

## 0.2.4

### Before you update
- Save a backup first (Settings > Backup). Your snippets move into the encrypted command vault the first time you unlock; if you go back to 0.2.3, it no longer shows them.
- 16 colour themes were removed (see below). If you use one of them, the app falls back to the default dark theme.

### What's new
- Device passwords: import addresses, users and passwords from Excel or CSV under Settings > Device passwords. A host without a password of its own uses the row with exactly its address. If an address has several users you choose one; passwords are never tried one after another. The whole list is encrypted and needs a master password.
- Command vault (Ctrl+Shift+K) replaces snippets: saved commands open beside the SSH tab, those for this kind of device first. Commands can ask for values, show their final text before they run, and ask again when they are known to be dangerous. Build your own groups by pasting a list with one command per line. Comes with 161 ready-made commands that only read, for Proxmox/Ceph, Docker, Ubuntu/Debian, PostgreSQL, ESXi, Nutanix, Huawei, Juniper, Cisco, FortiGate and Palo Alto.
- Search in the terminal (Ctrl+Shift+F) through the whole scrollback, with case and regular expression options.
- Web addresses in the terminal open in your browser with Ctrl+click.
- SSH servers that ask questions during login (keyboard-interactive), such as some ESXi hosts or servers with one-time codes. The stored password answers only the password question; everything else is asked in the tab.
- Edit several hosts at once: select them with Ctrl or Shift+click and press F2. You see how many hosts change before saving and can undo the last change.
- Colours: 8 PuTTY colour schemes replace 16 older two-colour themes, and Settings > Terminal > Colour palette gives the terminal colours of its own.
- "Scrollback lines" in Settings > Terminal is now called "Terminal line limit" (100 to 100,000).
- A neon sign greets you while the app starts. Any key or click skips it, and it stays off when Windows animations are turned off.

### Fixes
- A saved command could be sent again by accident: after a click on a snippet's run button, Space or Enter pressed to page through long output (---(more)---) ran it once more. A double click now sends a command only once, and nothing is sent while the device waits at such a prompt.
- Resizing the window during a slow SSH login now reaches the server.
- The Send button for several tabs is off while the text is empty.

### Security
- Saved commands are stored encrypted, and encrypted backups now include them and the device passwords.
- Copied passwords stay out of the Windows clipboard history and are cleared after 30 seconds.

### Good to know
- Save a password-protected Excel file without its password before importing it, and delete that copy afterwards.
- The ready-made commands have not been tried on real devices of every type yet. Check the preview before you run one.
