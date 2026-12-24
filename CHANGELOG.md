# Changelog

The text of every GitHub release comes from this file, see [docs/releasing.md](docs/releasing.md). Newest version first. Texts of versions before 0.2.4 are on the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page.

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
