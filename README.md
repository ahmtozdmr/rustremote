<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" alt="RustRemote">

# RustRemote

**All your remote connections in one window.**<br>
SSH, SFTP, RDP, VNC, serial consoles and web pages in tabs, Windows shares one click away, with an encrypted vault behind them.

<a href="https://apps.microsoft.com/detail/9PJ9T9NL17GG">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="https://get.microsoft.com/images/en-us%20light.svg">
<img src="https://get.microsoft.com/images/en-us%20dark.svg" width="220" alt="Download from the Microsoft Store">
</picture>
</a>

**Free on the Microsoft Store.** Checked for malware and signed by Microsoft, with updates through the Store.<br>
<sub>Also on [GitHub](https://github.com/ahmtozdmr/rustremote/releases) as an installer and a portable version, and as a [package for Ubuntu](#linux).</sub>

[![Windows 10 and 11](https://img.shields.io/badge/platform-Windows_10_%7C_11-0078D4)](https://apps.microsoft.com/detail/9PJ9T9NL17GG)
[![Ubuntu 22.04 and 24.04](https://img.shields.io/badge/Ubuntu-22.04_%7C_24.04-E95420?logo=ubuntu&logoColor=white)](#linux)
[![Total downloads](https://img.shields.io/github/downloads/ahmtozdmr/rustremote/total?label=downloads&color=2EA44F)](https://github.com/ahmtozdmr/rustremote/releases)
[![Rust](https://img.shields.io/badge/built_with-Rust_and_Tauri_2-B7410E?logo=rust&logoColor=white)](#building-from-source)
[![MIT or Apache-2.0](https://img.shields.io/badge/license-MIT_OR_Apache--2.0-2EA44F)](#license)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/rustremote/)

English | [Türkçe](README.tr.md)

<a href="https://apps.microsoft.com/detail/9PJ9T9NL17GG">Microsoft Store</a> · <a href="https://rustremote.app/">Website</a> · <a href="https://github.com/ahmtozdmr/rustremote/releases">Download</a> · <a href="#what-it-does">Features</a> · <a href="#security">Security</a> · <a href="#keyboard-shortcuts">Shortcuts</a> · <a href="#known-limitations">Limitations</a> · <a href="#building-from-source">Build</a>

</div>

[![RustRemote with a connection tree on the left and an SSH terminal in the active tab](docs/readme/ssh.png)](docs/readme/ssh.png)

<sub>Sample servers with documentation addresses and sample output. The screenshots were captured on Linux, so fonts look slightly different on Windows.</sub>

RustRemote is an open source remote connection manager for Windows and [Ubuntu](#linux). It keeps connections and passwords in an encrypted vault and is written in Rust and Tauri 2 as a replacement for mRemoteNG.

| Everything in tabs | Your passwords stay yours | Easy to move in |
|---|---|---|
| Terminals, files, remote desktops and web pages in one window, grouped by folder or panel.<br><br>`Ctrl+K` finds any host from anywhere. | Argon2id and AES-256-GCM vault on your own computer.<br><br>One login per folder or Windows domain, or your Excel list of device passwords, instead of typing them per host.<br><br>No account and no personal data sent. Encrypted automatic backups. | Imports `confCons.xml` from mRemoteNG with folders, passwords and inheritance.<br><br>CSV import and export. English and Turkish interface, with German, Spanish and French as a beta. |

## What it does

| Protocol | How it works |
|---|---|
| **SSH** | Built-in terminal (xterm.js, WebGL) that colours prompts, commands, states and IP addresses, also on switches that send no colours. Login with a password, a private key, the keys of an SSH agent (OpenSSH agent of Windows or Pageant, the private key never reaches the app) or the questions of the server (keyboard-interactive, e.g. ESXi or one-time codes): the stored password answers only the password question, everything else is asked in the tab. The key of a new host is shown and saved once you accept it; if it changes later, the connection stops and a warning appears. Old switches that only know SHA-1 key exchange or CBC ciphers can be connected to as well: these algorithms are used only when the server offers nothing newer, and the tab says so. The status bar shows the key exchange in use and whether it is post-quantum. |
| **SFTP** | Side panel over the same SSH session: browsing, drag and drop of files and whole folders, downloading folders, selecting several items, new files and folders, renaming, deleting (folders only when empty). A second pane can show your own computer or another server beside this one, and files and folders can be copied from server to server without being saved on your computer. Small text files open in a built-in editor, which can save with `sudo`. Server support is detected automatically. Transfers wait in a queue with size, speed and remaining time; they can be paused, cancelled and limited in speed, and continue where they stopped after a lost connection. Folder bookmarks, permissions and owner, and comparing the two open folders are included. |
| **Docker** | Containers of an SSH host in a window: search, state and health, those with a problem first. Log and shell open in tabs under the name of the host; a log begins with as many lines as you choose, live or not, with or without the time. Restart asks first. It uses the `docker` command of the server, with `sudo` where your user needs it; nothing is installed there and no port is opened. |
| **Linux services and logs** | Services of an SSH host with systemd in a window: those of the operating system stay hidden until asked for, failed ones come to the front with one click, start, stop and restart ask first and name what stops too. The SSH service cannot be stopped there, so you do not lock yourself out. Logs of one service or of the whole server, by level and time. It uses `systemctl` and `journalctl` of the server, with `sudo` where your user needs it; nothing is installed there and no port is opened. |
| **Windows services and events** | Services and event log of a Windows server in a window, without a remote desktop: those that came with Windows stay hidden until asked for, what should run but does not comes to the front with one click, start, stop and restart ask first, errors of the System and Application logs with their text. Uses the interfaces of Windows itself (port 445 or 135); nothing is installed on the server. Windows only. |
| **RDP** | Embedded viewer (IronRDP), on Windows also the system's own RDP control (`mstscax`) inside the tab, or `mstsc.exe` in a separate window. NLA, two-way text and file clipboard, automatic reconnection after a lost connection; signing out closes the tab. When a connection fails, the tab says in a few words what happened and what to try. The shared clipboard can be turned off, for all hosts or for one. Hosts without a password of their own can use the login of their Windows domain. The embedded viewer shows progress, speed, remaining time and a cancel button at the top of the tab while files are copied; the status bar shows it from every tab. |
| **VNC** | Embedded viewer with a shared clipboard for text and a view-only option. |
| **SMB** | On Windows, `C$`, `D$`, `ADMIN$` or any other share of a host opens in File Explorer with the login stored in the vault, once you are connected to the host. Files can also be copied from a share of one server to another in a window with two panes, without saving them on this computer. |
| **Web** | WebView2 tab inside the app or a separate Chrome/Edge window. Optional automatic login. Accepting self-signed certificates is turned on per connection, or for all web hosts under Settings > General, and stays in a separate profile, so other pages are not affected. Windows opened by a page (e.g. the remote console of a server management page) open separately with the same session. |
| **Serial (COM)** | The console cable of a switch in a terminal tab, with the same colours, command vault, split view and session log as SSH. The ports of the computer are listed; speed and format can be set per host or folder. **BREAK** in the status bar interrupts the start of a device. |

### Switches, old ones included

Interface states, errors and addresses stand out even when the device sends plain text. Devices that only know outdated algorithms can still be reached, and the tab's right-click menu can write its session to a file.

[![Coloured output of a switch in an SSH tab with the session log on](docs/readme/switch.png)](docs/readme/switch.png)

### Your commands beside the terminal

`Ctrl+Shift+K` opens the command vault next to the SSH tab, with the commands for this kind of device first. Start with ready-made ones for 34 device types or write your own in your own groups. Every command has a copy button, for a remote desktop or any other window. Commands can ask for values and show their final text before they run; those known to be dangerous ask once more.

[![Command vault next to an SSH tab, with a command that asks for an interface](docs/readme/commands.png)](docs/readme/commands.png)

### Device passwords from your Excel list

Import addresses, users and passwords from Excel or CSV once, and every host without a password of its own uses the row with exactly its address. The preview shows what is new or conflicting without showing a password. The whole list is encrypted in the vault.

[![List of device passwords in the settings](docs/readme/devices.png)](docs/readme/devices.png)

### Files next to the terminal

The SFTP panel opens over the same SSH session, so there is no second login. Open it with the **SFTP** button at the bottom right or `Ctrl+Shift+S`. Drag files or folders in, create, rename and delete, and follow every transfer with speed and remaining time. On Linux servers it opens in the folder the terminal is in. Transfers wait in a queue and can be paused or limited in speed; after a lost connection they continue once the tab is connected again.

[![SFTP panel next to the SSH terminal of the same server, with three downloads in the queue](docs/readme/sftp.png)](docs/readme/sftp.png)

Text and configuration files can be edited without downloading them: right-click a file and choose **Edit**. If the file changed on the server in the meantime, you are asked before anything is overwritten.

[![Configuration file of the server open in the editor](docs/readme/editor.png)](docs/readme/editor.png)

### Hosts behind another server

Some hosts can be reached only from an SSH server. Choose that server once as the **Jump server** in the properties of the host, or of a folder for every host inside. A double click then opens SSH, SFTP, RDP, VNC and web pages through it by itself, and the status bar names the server.

[![Properties of a folder with the jump server for every host inside](docs/readme/jump.png)](docs/readme/jump.png)

For a database or a page that is not in your list, forward a port: right-click an SSH host, choose **Tools > Forward a port**, and use the copied address in your own program.

[![SSH port forwarding with two open tunnels and one closed](docs/readme/forward.png)](docs/readme/forward.png)

### Docker containers of a server

Right-click an SSH host and choose **Tools > Docker**. The containers with a problem stand at the top. A log or a shell opens in a tab, and the window stays open beside it.

[![Containers of a server, with the log of one of them in the tab behind](docs/readme/docker.png)](docs/readme/docker.png)

### Services of Linux and Windows servers

See what runs on a server, what has failed, and start, stop or restart it, without typing commands or opening a remote desktop. The list shows the services you installed; those of the operating system stay hidden until you ask for them. Before anything stops, you are asked and see what stops with it. Nothing is installed on the server.

**Linux:** right-click an SSH host and choose **Tools > Services and logs**. The **Log** button shows what a service wrote, and the logs of the whole server can be searched and filtered by level and time. For servers with systemd.

[![Services of a Linux server, two of them failed](docs/readme/linux-services.png)](docs/readme/linux-services.png)

**Windows:** right-click a Windows host and choose **Tools > Services and event log**. What should run but does not is marked in red. The second tab shows the errors of the System and Application logs with their text. Only in RustRemote for Windows, with a login that is an administrator of the server.

[![Services of a Windows server, two automatic ones not running](docs/readme/windows-services.png)](docs/readme/windows-services.png)

Both menu entries are shown in Advanced mode; `Ctrl+K` finds them in every mode.

### Windows shares in File Explorer

Connect to a host with RDP or VNC, then right-click it or its tab and open `C$`, `D$`, `ADMIN$`, all shares or one of your choice. RustRemote signs in with the login stored for that host; no drive is mapped and no password is saved in Windows.

[![Right-click menu of a Windows host with its shares](docs/readme/smb.png)](docs/readme/smb.png)

**Copy to another server** in the same menu puts the shares of two connected servers side by side. Files and folders go from one to the other without being saved on this computer.

[![Two file servers side by side while files are copied from one to the other](docs/readme/smbcopy.png)](docs/readme/smbcopy.png)

### Remote desktops inside the tab

VNC and RDP sessions open in the same window as your terminals. On Windows, RDP can also use the system's own control inside the tab or a separate `mstsc.exe` window. The picture shows a VNC session.

[![A Linux desktop over VNC in a tab](docs/readme/vnc.png)](docs/readme/vnc.png)

### Find a host in two keys

`Ctrl+K` searches connections and commands. Once a host was checked, its dot shows whether it is reachable: green is online, amber means the device is on but its service does not answer, red means no reply.

[![Command palette listing hosts with their protocol, address and status](docs/readme/search.png)](docs/readme/search.png)

The box below the list finds hosts by name, address, tag or description. What you typed is marked in the results, and the host you pick stays amber in the list.

[![Search box below the host list with two results, the typed letters marked](docs/readme/find.png)](docs/readme/find.png)

### Bring back what was deleted

Press **Undo** right after deleting, or open **Recently deleted** in the main menu within 30 days. Hosts and folders go back to their place with their password and settings.

[![List of deleted hosts and folders with the days that are left](docs/readme/deleted.png)](docs/readme/deleted.png)

### Fill the list without typing

The IP scanner shows which hosts of a subnet answer, with their names and open ports, and marks the ones you already have. You pick the others and add them to a folder. Scan only networks you are allowed to scan.

[![IP scanner with the hosts of a subnet, their open ports and three of them picked](docs/readme/ipscan.png)](docs/readme/ipscan.png)

Virtual machines can be read from Proxmox VE, Proxmox Datacenter Manager, VMware and Nutanix with a login that may only read. The picture shows a Datacenter Manager with three clusters.

[![Import window with the servers and virtual machines of three Proxmox clusters](docs/readme/import.png)](docs/readme/import.png)

### Dark or light

Five looks, from the classic one to neon light and a bar on the left, each with every theme. All but the classic one open with a start page: your last hosts, your workspaces and the state of all hosts. Many themes, or simply the one your system uses. The terminal can have a colour palette of its own. The Properties panel edits the selected host without opening a dialog.

[![Start page of the Neon look with the last hosts and the state of all hosts](docs/readme/start.png)](docs/readme/start.png)

[![Light theme with the Properties panel open](docs/readme/light.png)](docs/readme/light.png)

### Every feature in detail

New installations start in **Basic** mode, which hides what most people do not need: the network tools, commands for several hosts and rarely used settings, for example. **Basic / Advanced** at the top left of the settings window, or in the main menu, shows everything. `Ctrl+K` finds a hidden tool by its name in both modes, and settings you have changed stay visible.

<details>
<summary><b>Organization and search</b></summary>

- Connection tree with folders: drag and drop, favorites, recent connections.
- Online dots: green for online, amber when the device is on but the port of its service is closed or silent, red for no reply or an unknown name, grey for not checked yet. A host is checked when you click it, a folder with **Check status** in its right-click menu; the automatic check is off until you switch it on under Settings > General. A closed folder shows how many of its hosts are online.
- Jump server for a host or a folder: SSH, SFTP, RDP, VNC and web pages, Docker, commands on several hosts and the configuration backup go through it. One login serves all hosts behind the same server and ends shortly after the last tab. A jump server can have one of its own, up to five in a row. If it is missing or refuses, you get an error; the app never connects directly instead. The setting is shown in Advanced mode, and in Basic mode among the other fields.
- Tags for hosts and folders; the tag of a folder counts for every host in it. `#tag` in the search box finds them.
- Smart folders show the hosts that match a rule such as `ssh + #proxmox + 10.20.*`; `|` means or, `-` means not.
- Colours: right-click a folder or host and choose **Name, colour, tags, type > Colour**. Hosts take the colour of their folder, and their tabs show it.
- Settings inherited from folders: user name, password, protocol and protocol options.
- The search box below the tree finds hosts by name, address, tag or description and shows the chosen one in its folder; `Ctrl+K` opens the command palette from anywhere.
- Host counts in the tree and on folders.
- Team lists: a shared, encrypted host list in a synced SharePoint library, a network folder or on an SFTP server. Colleagues join with an invitation file and a code; administrators change it, others can propose changes, and what was deleted can be restored. A spare key in a file of its own saves the list when the computer of its only administrator is lost. Switch it on with Settings > General > Show team lists. [How it works and its limits](docs/team-list.md).
- Tabs grouped by panel or folder and sorted by dragging within their group; reconnecting and closing several tabs from the tab menu. An SSH tab keeps its output when it is reconnected; a line with the time marks where the new session starts.
- Closing the panel, the tab or the app, or reconnecting, asks for confirmation while files are being transferred; if confirmed, incomplete files are deleted.
- Two SSH terminals side by side or one above the other, from the tab menu, the status bar or the menu of a host. `Ctrl+Shift+E` goes to the other one.
- Workspaces: save the open tabs under a name such as "Morning check" and open them together later, with their order, split terminals and SFTP panels. They open from the status bar, the menu, the start page or `Ctrl+K`.
- An SSH tab in its own window, for example on a second monitor: from the tab menu, or by dragging the tab out of the window. The connection and the running program go on. Closing the window brings the terminal back.
- One tab per host: clicking an open host again switches to its tab. For SSH, a second tab can be opened from the right-click menu.
- Opening all connections of a folder at once.
- Editing several hosts at once: select rows with `Ctrl` or `Shift`+click and press `F2`. Folder, user name, panel, icon, port and protocol settings change together, only what you tick changes, the number of affected hosts is shown before saving, and the last change can be undone. Passwords are never changed this way.
- Domain logins: one user and password per Windows domain, for any number of domains. An RDP host without a password of its own uses the login of its domain; only an exact match counts. The Properties panel shows which login will be used.
- Device passwords: import `IP, host name, user, password` rows from Excel or CSV. A host without a password of its own uses the row with exactly its address; if there are several users you choose, passwords are never tried one after another. The whole list is encrypted, including addresses and users, and needs a master password.
- Default login: one login for every host without one of its own. Its password goes only with its own user name; a host with another user name asks for a password. When you change it, the app lists the hosts and folders that store the old password themselves and updates those you tick.
- Duplicate hosts (main menu > Tools): entries with the same address, protocol and port side by side, with their folder, user name and whether they have a password of their own. Nothing is deleted by itself.
- Recently deleted (main menu): deleted hosts and folders can be restored for 30 days, to their folder and with their password and settings. They are kept encrypted in the vault and are not part of a backup.
- Missing user name or password: SSH and RDP tabs ask for what is not stored and can save it to the vault.
- Status bar: TCP latency, connection time, RDP resolution and the SFTP button.
- Connecting without saving (`Ctrl+Shift+Q`): `user@server:port`, `ssh://`, `rdp://`, `vnc://`, `https://`, `COM3`.

</details>

<details>
<summary><b>Tools</b></summary>

- TCP port test: right-click a host (under Tools) or use the Tools panel to try a single port, a list or a range (`22,443,8000-8010`, up to 64 ports). The result is open, closed or timed out.
- Password generator, in the Tools panel beside the open session and in `Ctrl+K`: choose the length and the kinds of characters; look-alikes such as 0 and O are left out. The password is saved nowhere.
- IP scanner: **+** above the list, or type a subnet into the port test. Scans one subnet such as `192.168.1.x`, at most 256 addresses at a time, and lists the hosts that answer with their name and open ports (SSH, RDP, VNC, web, Proxmox VE, Prism or your own ports). You pick what is added to a folder; hosts already in the list are marked. The scan is paced and can be stopped. Scan only networks you are allowed to scan.
- Ping and live monitoring: right-click a host, a folder or a selection and choose Ping. RustRemote pings the hosts in the list every few seconds and shows loss, response time and when each one went and came back. Saved hosts and addresses that are not saved can be added to the open window, and hosts taken out of it or paused. It can tell you when a host is back, and copies a short text for your maintenance record. Hosts that never answer a ping are asked on their connection port. Up to 250 hosts; it stops when RustRemote quits. The ping size can be changed and splitting forbidden (DF), to find the MTU of a path.
- Configuration from a template: a template with variables such as `{{ip}}` and an Excel or CSV table give one text per device to copy or save. A device with a missing value gets no text. Nothing is sent to a device. Templates are kept encrypted in the vault, the table is not kept.
- SSH port forwarding: a port that only an SSH server can reach opens on `127.0.0.1` of this computer, for a browser, a database program or Remote Desktop. Nobody else in the network can use it. Tunnels are saved, show their connections and data, and stay open when you close the window; the status bar counts them.
- Temporary file server (TFTP) for the software of a switch or firewall. It gives the files of one folder to one address, read-only, and closes after the time you chose (two hours at most). TFTP itself has no password and no encryption.
- Device types: give a host or a folder a type such as a switch, firewall or server; the hosts in the folder inherit it. Without one, RustRemote tries to tell the type from the SSH identification, the name or the folder's name. Network tools appear only on network devices, and the ready-made commands follow the type.
- Management pages: right-click an SSH host to open its Proxmox, Proxmox Backup, Proxmox Datacenter Manager, iDRAC/iLO, ESXi, Nutanix Prism, FortiGate or Palo Alto page, or an address of your own, in a tab. The choice is remembered and can be set for a whole folder. The login is the web entry of the device passwords; an `https` page on the host's own address can also use the SSH login.
- Shares in File Explorer (Windows): connect to a host with RDP or VNC, then right-click it or its tab to open `C$`, `D$`, `ADMIN$`, all shares or a share of your choice with the login stored for that host. Nothing is mapped or saved in Windows, and the connection can be closed from the same menu. TCP port 445 must be reachable. Settings > Shares (SMB) can require encryption or switch the shares off.
- Copy between two servers (Windows, SMB): a window with the shares of two connected servers, for files and folders in both directions, by button or drag and drop. The data goes through the memory and the network of this computer, not over its disk. The copy goes on when you close the window, with its progress in the status bar; quitting RustRemote cancels it, after asking you. Before existing files are replaced you are asked once; a file is replaced only when its copy is complete, and an unfinished copy is removed.
- Tracert: right-click a host or its tab and choose Tools > Tracert. The way to the host appears inside RustRemote, hop by hop, with address, name and three times each; saved hosts on the way show their name from your list. In the Tools panel it also takes an address that is not saved. The result can be copied as text. IPv4 only.
- External tools under Tools in the right-click menu of every host: add your own programs, such as WinBox or Wireshark. They get its address, port, user name, domain and name through variables like `{{host}}` and can run in a command window that stays open. There is no variable for the password on purpose.
- Text editor for files on the server: line numbers, find and replace, `Ctrl+S` to save, LF or CRLF line endings. UTF-8 text up to 2 MB. If the login may not write the file, nothing changes on the server, your edits stay open and saving with `sudo` is offered.
- Broadcast: send a command or your typing to several SSH tabs. Tabs can be left out one by one, in the Tools panel or the tab menu; the tabs it goes to are marked.
- A command on several hosts without opening tabs: choose the hosts by selection, folder, smart folder or rule, check the list with address, user and command, then confirm. Nothing connects before that. Risky commands need the number of hosts typed and can be tried on one host first. The table shows the result per host, puts equal outputs together and can be saved as CSV.
- Configuration backup of network devices: add Huawei, Juniper, Cisco, FortiGate and Palo Alto devices or whole folders to a list and back them up with one button. The list stays, with the last result next to each device; devices selected in the tree open in the same window. One reading command per vendor is sent and shown before the start; no setting of the device is changed. Configurations are stored encrypted, a new version is added only when something changed (10 per device at most), and the changed lines are shown with their section. Needs a master password.
- Daily configuration backup, off by default: with one switch, RustRemote reads the same list once a day by itself while the app and the vault are open. Changed lines are listed by day, and the status bar says how many devices changed. A missed day is caught up the next time. It asks nothing and accepts no new SSH host key; a login that a device refuses is not tried on the other devices, so that the account does not get locked.
- Search and audit in the backed up configurations, without connecting to any device: "VLAN 120" also finds ranges such as `100 to 130`. The audit checks simple rules (a line must be there, or must not be there): Telnet, web management without encryption, the SNMP names `public` and `private`, NTP, syslog, and rules of your own. Every result shows the date of the backup it was read from.
- Before and after a change: reads the interfaces, neighbours, BGP and OSPF state, and the route and MAC counts of a device or folder, reads them again after the change, and shows only the differences. Lines the program does not know are shown as the device wrote them. The last 20 changes are kept, encrypted.
- Device inventory: model, serial number, software version and uptime in one list, for stacks and clusters with every unit. Finds devices older than a given version, saves as CSV.
- Ports and neighbours: "Where is this device plugged in?" finds the switch, port and VLAN of an IP or MAC address from the tables of your switches, starting in the folder of the host, and a panel beside the terminal of a switch or firewall lists the ports of a device with their neighbours, errors and descriptions. Huawei, Juniper, Cisco IOS and NX-OS, Arista, HPE Comware, Aruba, FortiGate and Palo Alto. Only reading commands are sent and they are shown before the start; what was read stays in memory only.
- Ask a firewall for the rule: enter source, destination and port, and the FortiGate, Palo Alto or Juniper SRX says which of its rules applies. No traffic is sent and the command is shown first. For a FortiGate, the name and action of the rule are added from its configuration backup, if there is one. A port test that times out leads there too.
- Packet capture on a FortiGate: the packets are written to a Wireshark file (`.pcapng`) with interface name and direction, without a separate converter. 5,000 packets and 10 minutes at most; at the limit it stops on the firewall too.
- Command vault (`Ctrl+Shift+K`): ready-made and saved commands beside the SSH tab, those for this kind of device first. Click one to run it, or use its copy button; without an SSH tab the vault opens in the sidebar for copying, and with a remote desktop in front the Windows commands come first. **New group** takes a pasted list with one command per line and the words of the hosts it is for; groups can be renamed, joined, deleted, and passed on as a file. Commands can ask for values (`{{container}}`, `{{lines=100}}`), show their final text before they run and ask again when they are known to be dangerous. Nothing is sent while a device waits at a pager such as `---(more)---`. 617 ready-made commands that only read, for 34 device types in three categories: network and firewall (Huawei, Juniper, Cisco, FortiGate, Palo Alto, HPE, Aruba, Arista, Extreme, MikroTik and others), systems (Proxmox/Ceph, Docker, Kubernetes, Linux, Windows Server, ESXi, Nutanix, iDRAC) and databases (PostgreSQL, MySQL/MariaDB, SQL Server, Redis, MongoDB). Settings > Command vault switches each type or a whole category on or off. Search for a command of one maker, such as `show ip arp`, to see it for the others.
- When a terminal asks for a password (`sudo`, `su`), a button types the stored password of the host. It does not show in the terminal or the session log.
- Safe paste: several lines open a window first, with the device, the text and the lines that can stop or delete something. They can be sent line by line; an error, a warning or a question of the device stops it. Settings > Terminal: always, not on Linux servers, or never.
- Rollback countdown: after `commit confirmed` (Juniper) and the similar commands of Huawei, Cisco and FortiGate, the status bar counts down until the device takes the change back, also when the connection is lost. A change that was not saved is pointed out before you close the tab.
- Select an address in the terminal: the status bar names the maker of a MAC address with its other ways of writing, and the host of an IP address. The list of makers is part of the app. An IP calculator for IPv4 and IPv6 is in the Tools panel.
- Search in the terminal (`Ctrl+Shift+F`): the whole scrollback (5,000 lines by default, up to 100,000 under Settings > Terminal > Terminal line limit), with case and regular expression options; new output is included while the search is open.
- Web addresses in the terminal open in the browser with `Ctrl` + click. The address that really opens is shown first.
- Coloured terminal: prompt, typed command, words such as error, warning, up and down, and IP addresses get a colour even when the server sends none (switches). The server's own colours, full-screen programs, copied text and the session log stay untouched. Can be switched off under Settings > Terminal.
- SSH session logging: terminal output is written to a file, keyboard input is not recorded. Off by default; the right-click menu of an SSH tab switches it on and off for that tab while it runs, and an icon on the tab shows that it is on. If you like, every line begins with the date and time.
- Every device has its own log folder, named after the device and its address. A log file begins with the name, IP address, port, user and start time.
- Limits for logs that start by themselves: a file that reaches its size or number of lines goes on in a new one (10 MB or 100,000 lines), and beyond a total (1000 MB) or an age of your choice the oldest are deleted. Logs you start by hand have no limit and are never deleted.
- Session logs in the app: listed by host with the names of your connections, with a search in all of them or in one; a click on a result opens the log at that line. Open them from Tools in the main menu, the right-click menu of an SSH host or the icon in the bottom bar.

</details>

<details>
<summary><b>Vault and backup</b></summary>

- One-time recovery key, automatic locking, opening with Windows Hello and an optional passwordless mode. How everything is protected is described under [Security](#security).
- Automatic encrypted backup (`.rustbackup`): daily or weekly, keeping the last N files. It includes the command vault, the external tools, the device passwords, workspaces, smart folders, templates, your audit rules, the newest configuration of each device and the app settings. Team lists, the key of a list's administrator, Windows Hello and the inventory are not in it. When you restore it, you choose whether to take over the settings; external programs in it and security settings it would loosen are shown and need your consent. The backup password is separate from the vault password. Every backup is opened again after it is written; Settings > Backup shows how many hosts were found in it, and one that does not open never replaces an older one.

</details>

<details>
<summary><b>Import, export and appearance</b></summary>

- mRemoteNG `confCons.xml` import: folders, passwords, panels and inheritance settings. RAW hosts are converted by their port.
- CSV import and export, encrypted `.rustbackup` export and restore. Export everything or a single folder with its subfolders, also from its right-click menu.
- Import from Proxmox VE, Proxmox Datacenter Manager, VMware (vCenter or a single ESXi host) and Nutanix (Prism Central or Prism Element): reads servers, virtual machines and containers, shows what is new, changed or gone, and takes over only what you pick; nothing is deleted. A login that may only read is enough (`PVEAuditor`, `Auditor` in Datacenter Manager, `Read-only`, `Viewer`). Addresses of virtual machines come from the QEMU guest agent, VMware Tools and Prism. Names can be changed while importing, and a later import keeps them. A Datacenter Manager is recognised by port 8443 in the address (`192.168.1.20:8443`). It shows all its clusters at once but does not pass on guest agent addresses; those are read from each cluster with a login of its own. Open the import with **+** above the list, or right-click the vCenter, ESXi, Prism or Proxmox host itself, also when it is saved as a web host.
- Five looks (Classic, Plain, Neon, Cabin, Neon cabin) under Settings > Theme and look. All but the classic one have a start page with your last hosts and the state of all hosts.
- Many dark and light themes for every look, following the system theme, choice of terminal font, a separate colour palette for the terminal (Settings > Terminal).
- Interface in English and Turkish, and as a beta in German, Spanish and French: Settings > General > Language. No native speaker has read the beta texts yet; please report mistakes in an [issue](https://github.com/ahmtozdmr/rustremote/issues).
- One copy at a time: starting RustRemote while it is open brings the open window to the front. Installed, portable and Microsoft Store copies keep separate data and do not affect each other. Can be turned off under Settings > General.
- A neon sign with a quiet lamp sound greets you at startup. Any key or click skips it; the sign and the sound can be turned off under Settings > General.
- Update check: shows a new version in the status bar. The installed and the portable copy ask GitHub Releases at startup, at most once a day; the Microsoft Store copy asks the Store. Once you agree, the app downloads the new version while you keep working, checks it, and installs it after a second question. A portable copy in a write-protected or network folder shows the download page instead. No personal data is sent. It can be turned off under Settings > General.
- Beta versions, if you want them: Settings > General > Get beta versions too. Off by default, not in the Microsoft Store copy. A beta copies your vault before it opens it for the first time; if you turn the switch off again, you stay on the beta until the next stable version comes out.

</details>

## Security

RustRemote holds the keys to your servers, so this section says what it protects, how, and where the protection ends. The code is open: every statement here can be checked in this repository. There has been no independent security audit so far.

### Where your passwords are

- **On your computer only.** There is no account, no cloud service of ours and no telemetry. The vault is one SQLite file ([location](#where-data-is-stored)). The one exception is a team list, if you found one: it holds hosts and, if its administrators enter them, shared passwords for devices, never your own. It is encrypted and signed before it is written, and shared passwords are encrypted again for the people who may use them ([design and limits](docs/team-list.md)).
- **Encrypted with AES-256-GCM.** Every password has its own random nonce and is bound to its entry, so changed or swapped data is refused. The key is derived from your master password with Argon2id (64 MiB memory, 3 passes, 4 lanes, random salt). The master password itself is never stored.
- **Encrypted as a whole:** the device password list with its addresses and users, the command vault, the external tools, device configurations, your audit rules, and what was read from devices for the inventory and before or after a change.
- **The host list is encrypted too** (from 0.3.6, with a master password): names, addresses, user names and settings of connections and folders, domain names with their users, tags, smart folders, workspaces, SSH host keys and RDP certificates. A vault of an older version is converted only after you agree; 0.3.5 and older cannot open it afterwards.
- **Not encrypted in the file:** how many connections and folders there are and how they are nested, when connections were last used, and the settings of the app itself. Without a master password the host list is plain text. Session logs, the app log and old copies of the vault can contain host names, so disk encryption such as BitLocker still makes sense.
- **Changes from outside are noticed.** With a master password, the vault also keeps an encrypted record of its hosts, folders, trusted server keys, domain names and the settings that protect connections. If somebody changes them in the file, the vault stays locked after the right password and shows what is different; it opens only if you accept that. A version up to 0.3.4 does not keep the record, so changes made with it are shown too. Not noticed: the whole file replaced by an older copy of itself, tags and other things that lead to no server, and anything in a vault without a master password.
- **Forgotten master password:** nobody can recover it, us included. The optional recovery key has 120 random bits, is shown once and is not stored. It works once and ends when the master password changes.
- **Windows Hello** (off by default) can open the vault instead of the master password. The vault key is then kept a second time, encrypted with a key that is made from a signature of Windows Hello; without your approval there is nothing to read in the file. What to keep in mind:
  - **Anyone who knows your Windows PIN can open the vault**, and so can every finger or face added to Windows. A weak PIN undoes a strong master password.
  - A program that runs under your Windows account can show the same Windows Hello question. If you approve it, that program can get the key. After a lock RustRemote asks once, when you are back at its window. Approve only then, or when you have just asked for it.
  - The master password always works, is asked for every 14 days, and is needed to change it, to create a recovery key and to turn Windows Hello on. These are rules of the app: they do not bind somebody who has your PIN and a program of their own.
  - The record is in no backup and is of no use on another computer. Changing the master password turns Windows Hello off. A computer without a TPM chip can use it only after locking, not when the app starts.
- **Locking** by hand, after idle minutes (15 for a new vault with a master password) or together with Windows wipes the key from memory, covers every window of the app and clears a password copied from the app. Open sessions, port forwarding and file transfers go on behind the lock screen, so what they need stays in memory; nothing new connects until you unlock. **Close the sessions when locking** (Settings > Security) ends them instead, which is safer. A separate `mstsc.exe` window is not covered. While the vault is open, its key is kept in a page of memory that Windows does not write to the page file, as long as Windows allows it. Hibernation and the short-lived copies made while the key is used are not covered. Deleted passwords are overwritten in the file.
- **Copied passwords,** recovery keys and invitation codes are kept out of the Windows clipboard history and cloud clipboard and are cleared after 30 seconds.

### How connections are protected

| Connection | Protection | Keep in mind |
|---|---|---|
| **SSH, SFTP** | The server's key is checked before any password is sent. If a known key changes, the connection stops with a warning. | The key of a new host is shown with its fingerprint and accepted only by you; a job on many hosts asks about all new ones at once. Settings > Security can turn the question off, then the first key is accepted without asking. Outdated algorithms are used only when the server offers nothing newer, and the tab says so. |
| **RDP** | TLS, with NLA (CredSSP) on by default. | The server's certificate is checked before the password is sent, unless you turn that off under Settings > Security. **IronRDP viewer:** a certificate from an authority your computer trusts is accepted, any other one is shown with its fingerprint and accepted only by you, and a changed one gives a warning. If NLA fails, it does not go on without NLA by itself; you can choose that in the tab. It learns of what you copy only while its tab is in front, and of copied passwords only when you press `Ctrl+V`. **`mstscax`:** Windows asks when it cannot verify the certificate. One you have accepted in the app for a server on port 3389 is entered in Windows as an exception, for `mstscax` and `mstsc.exe`; another certificate is asked about again. With the check off, both accept every certificate. With `mstscax`, every open session sees the clipboard as long as it is shared. **`mstsc.exe`:** Windows always checks it itself. |
| **VNC** | The login of the server. | The session itself is not encrypted, and the status bar says so. Use it on trusted networks, through a VPN or through a jump server; then only the way from that server to the host is unencrypted. |
| **Web** | Certificates are verified. Each site has its own browser profile, and pages cannot call the app. | Accepting self-signed certificates is off at first and your choice, per connection or for every web host without one of its own (Settings > General). Automatic login is switched on the same way and fills in only pages of the connection's own address; the default login and domain logins need it turned on for the host or its folder. On an `http:` page, or while any certificate is accepted, the tab says so; there the password is filled in by itself only if you turned that on for the host or its folder, otherwise you are asked once per address. SmartScreen is off in embedded tabs. |
| **Through a jump server** | An SSH connection to the jump server, with its own key check. The key or certificate of the host behind it is checked as well, under its real address. | The jump server sees where you connect. While a web page or Windows' own Remote Desktop runs through it, other programs on this computer can use the same way; nobody in the network can. 0.3.5 and older do not know the setting and connect directly. |
| **SMB** | Windows makes the connection. No password appears on a command line or is saved in Windows. | Encryption depends on your Windows and server settings, unless you require it in Settings > Shares (SMB). |
| **Import from Proxmox, VMware, Nutanix** | The certificate is checked before the login is sent. One that Windows does not trust is shown with its fingerprint and accepted only by you; a changed one gives a warning. The login of a Datacenter Manager is never sent to its clusters. | Compare the fingerprint the first time. Use a login that may only read; for Proxmox prefer an API token to a password. |

For the `mstsc.exe` mode the login is placed in Windows Credential Manager while the session runs and removed afterwards, also when you lock the vault or close the app, at the latest when you sign out of Windows. A login you had stored there yourself comes back. The password does not appear on a command line.

### What it is built on

Much of the protection depends on parts that others write. Some are built into RustRemote, others belong to your system or are programs you add.

**Built into the app.** A fix in one of these reaches you with a new version of RustRemote, so install updates.

| Part | Library | What to know |
|---|---|---|
| **SSH, SFTP** | [russh 0.67.1](https://crates.io/crates/russh/0.67.1), [russh-sftp 4.0.0](https://crates.io/crates/russh-sftp/4.0.0) | Written in Rust; no `ssh.exe` or PuTTY runs in the background. Prefers a key exchange that is also meant to withstand quantum computers (ML-KEM with X25519) and protects against the Terrapin attack, if the server supports it. We know of no independent audit. |
| **RDP** in the IronRDP viewer | [IronRDP 0.19.0](https://crates.io/crates/ironrdp/0.19.0), [sspi 0.24.0](https://crates.io/crates/sspi/0.24.0) for NLA | By Devolutions, written in Rust. Its authors test the core continuously with random broken data (fuzzing). We know of no published audit. |
| **TLS** for IronRDP, the update check and the imports | [rustls 0.23.49](https://crates.io/crates/rustls/0.23.49), [ring 0.17.14](https://crates.io/crates/ring/0.17.14) | TLS 1.2 and 1.3 only. An older version of both was [audited by Cure53 in 2020](https://cure53.de/pentest-report_rustls.pdf). |
| **VNC** | [vnc-rs 0.6.1](https://crates.io/crates/vnc-rs/0.6.1) | A small project. The answer to the server's password question is our own code; the protocol prescribes DES for it, which is weak today. We know of no independent audit. |
| **Vault and backups** | [aes-gcm 0.10.3](https://crates.io/crates/aes-gcm/0.10.3), [argon2 0.5.3](https://crates.io/crates/argon2/0.5.3), [rusqlite 0.44.0](https://crates.io/crates/rusqlite/0.44.0) with SQLite | An older version of the AES-GCM library was [reviewed by NCC Group in 2020](https://www.nccgroup.com/research/public-report-rustcrypto-aesgcm-and-chacha20pluspoly1305-implementation-review/). We know of no independent audit of the Argon2 library. |
| **Team lists** | [hpke 0.15.3](https://crates.io/crates/hpke/0.15.3), [ed25519-dalek 3.0.0](https://crates.io/crates/ed25519-dalek/3.0.0) | Cloudflare made [a review of its own](https://blog.cloudflare.com/using-hpke-to-encrypt-request-payloads/) of an older `hpke`; it has had no paid audit. |
| **App window and terminal** | [Tauri 2.13.1](https://crates.io/crates/tauri/2.13.1), [xterm.js 6.0.0](https://www.npmjs.com/package/@xterm/xterm/v/6.0.0) | Tauri 2.0 was [audited by Radically Open Security in 2024](https://github.com/tauri-apps/tauri/blob/dev/audits/Radically_Open_Security-v2-report.pdf). |

An audit of a library covers the version of that time and says nothing about how RustRemote uses it.

**Not part of the app.** These are kept up to date by their makers, not by us.

| Part | Used for | What to know |
|---|---|---|
| **Windows** | RDP with `mstscax` and `mstsc.exe`, SMB, Windows Hello, the check of certificates | Protected as well as your Windows is: install its updates. |
| **WebView2 Runtime** (Microsoft) | The interface and web tabs | Based on Microsoft Edge and [updated by itself](https://learn.microsoft.com/microsoft-edge/webview2/concepts/evergreen-vs-fixed-version). |
| **WebKitGTK** (Ubuntu) | The same on Linux | Comes with the updates of Ubuntu. |
| **OpenSSH agent, Pageant** | SSH login with their keys, if you choose it | The private key stays in the agent. |
| **External tools** | Programs you add yourself | They run with your rights. RustRemote does not check them. |

**How this stays current.** Every library in the app is fixed to one version with its checksum. GitHub compares all of them, also the ones they bring along, every day with the lists of known holes ([RustSec](https://rustsec.org/) and npm). That finds only what has been reported. Libraries whose authors have stopped working on them are listed there too; a few such libraries are in the app. The version numbers above are compared with the code before each release, and a release with old numbers is not built.

### What the app does on the network by itself

See also the [privacy policy](PRIVACY.md).

- Asks GitHub for the newest release, at most once a day, without personal data. It downloads and installs a new version only after you agree, and only if the file has the SHA-256 value GitHub gives for it. From 0.3.6 on the file must also carry the signature of the developer, whose key is not on GitHub, so someone who takes over the GitHub account of the project cannot send an update to installed copies ([how](docs/releasing.md#signature-for-the-update-inside-the-app)). The Microsoft Store copy asks the Store through Windows instead. Can be turned off under Settings > General.
- Off by default: with the automatic host check (Settings > General) it opens a TCP connection to the hosts on screen for the online/offline dots, and pings those that do not answer (Windows). A host you click is checked in any case.
- The interface is drawn by Microsoft's WebView2 Runtime, which has its own privacy terms.

### Files that leave the vault

- `.rustbackup` files are encrypted with a password of their own, also with Argon2id and AES-256-GCM.
- CSV exports with passwords, device configurations, audit results and inventories you save to a file, packet captures and SSH session logs are plain text. Packet captures hold real traffic, possibly with passwords, and are only written when you save them. Session logs hold the output of the server and are off by default.
- Web tabs keep cookies in browser profiles in the data folder. Files copied out of an embedded RDP session pass through the `%TEMP%` folder and are deleted when the session ends.
- The app log leaves out passwords and clipboard contents. It can contain host names and addresses, so look through it before you share it. Services that you start or stop on a server are recorded in `services.log` beside it with time, server, account and result, never a password (1 MB, two older files are kept). These files are not encrypted.

### What it cannot protect against

- Malware or another person using your Windows account while the vault is unlocked, or an administrator of the computer. Secrets are wiped from memory where possible, but the browser engine and Windows can keep copies.
- A weak master password when someone has a copy of the vault file.
- **Passwordless mode:** the vault is then opened with a key that is part of the app, so anyone with the file can read the passwords. Device passwords are refused in this mode.
- A changed installer: the packages on GitHub have no Windows certificate. Download them only from the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page of this repository, or install the app from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG), which signs its copy.

Libraries, code and history are [checked automatically](docs/security-checks.md) on GitHub.

Found a weakness? Please [report it privately](https://github.com/ahmtozdmr/rustremote/security/advisories/new), not in a public issue; without a GitHub account, write to [info@rustremote.app](mailto:info@rustremote.app). Never send real passwords or addresses. See the [security policy](SECURITY.md).

## Download and installation

> **Disclaimer:** RustRemote is free and provided as is, without any warranty. Use it only on systems you are authorized to access. The commands you send to devices and the backup of your vault are your own responsibility. RustRemote is not affiliated with Microsoft, VMware, Fortinet or the other companies named here.

Windows 10 or 11 and the WebView2 Runtime are required; WebView2 is already installed on most systems.

### Microsoft Store (recommended)

**[Get RustRemote from the Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG)**. It is free and the same app as on GitHub.

- Microsoft [checks every version](https://learn.microsoft.com/windows/apps/publish/publish-your-app/msix/app-certification-process) for viruses and malware and against the rules of the Store before it is published.
- Microsoft signs the package, so Windows installs it without a SmartScreen warning and would notice a changed file.
- Updates come from the Store. They can arrive later than on GitHub, because each one is checked first.

This check is not a security audit: nobody at Microsoft reviews how the app encrypts your vault. How that works, and where its limits are, is under [Security](#security); the source code is here to read.

### GitHub Releases

The [Releases](https://github.com/ahmtozdmr/rustremote/releases) page has the installer and a portable version for Windows and the package for Ubuntu. They are not signed with a Windows certificate, so [Windows may show a warning](#if-windows-shows-a-warning). Download the one that suits you:

| Package | File |
|---|---|
| Installer, asks for the language | `RustRemote_<version>_x64-setup.exe` |
| Portable | `RustRemote-Portable-<version>-x64.zip` |
| Ubuntu 22.04 and 24.04 | `RustRemote_<version>_amd64.deb` |

From 0.3.0 on, the app updates itself on Windows: click the new version in the status bar. By hand, run the installer of the new version. It installs over the old one, the vault and the settings stay. If the old version came from an MSI, the installer removes it on the way; Windows asks for the permission of an administrator once.

<a id="linux-beta"></a>

### Linux

For Ubuntu 22.04 and 24.04 on 64-bit Intel or AMD. Download the `.deb` file and run this in its folder:

```bash
sudo apt install ./RustRemote_<version>_amd64.deb
```

Not tested yet: RDP to Windows computers and serial ports. Please report what does not work in an [issue](https://github.com/ahmtozdmr/rustremote/issues), with the file `~/.local/share/org.rustremote.app/logs/app.log`.

What is different from Windows:

- The app does not update itself. Install the new `.deb` over the old one; the vault stays.
- RDP runs only in the embedded viewer: without sound, and not to old systems such as Windows 7 and Server 2012.
- Windows Hello and shares in File Explorer are not available.
- Web pages with a self-signed certificate, such as iDRAC, do not open in a tab. Choose the separate Chrome window for them.
- Serial ports need a right: `sudo usermod -aG dialout $USER`, then log in again.
- With the automatic lock on, the vault may lock while you work in a web tab.
- The temporary TFTP server does not start, because Linux keeps its port for administrators.

Ubuntu 20.04 cannot run it.

### If Windows shows a warning

This is about the packages from GitHub. They are not signed with a Windows certificate, so Windows does not know them; the version from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG) is signed. What the message says makes the difference:

- **"Windows protected your PC"**, or the browser calls the file "not commonly downloaded": SmartScreen has seen the file too rarely to judge it. It has not found a virus. If you downloaded the file from the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page of this repository, choose **More info > Run anyway**, or **Keep** in the browser.
- **"Threat found"** with a name such as `Trojan:...`: Defender blocked the file. Do not turn Defender off. Please report the name and the version in an [issue](https://github.com/ahmtozdmr/rustremote/issues).

To compare a file with the release, run `Get-FileHash <file>` in PowerShell and compare the result with the SHA-256 value GitHub shows next to it on the release page.

From 0.3.5 on, GitHub also keeps a signed record that the packages were built from the code in this repository. With the [GitHub CLI](https://cli.github.com/) you can check a file: `gh attestation verify <file> --repo ahmtozdmr/rustremote`.

### Where data is stored

- **Installed version:** `%APPDATA%\org.rustremote.app\rustremote.db`
- **Microsoft Store version:** `%LOCALAPPDATA%\Packages\OzdemirLabs.RustRemote_b2njq6qgeznrg\LocalState\rustremote.db`
- **Linux:** `~/.local/share/org.rustremote.app/rustremote.db`
- **Portable version:** the `data\` folder next to `rustremote.exe`. The update inside the app replaces only `rustremote.exe`. When updating by hand, copy this folder next to the new version.

Each of them has its own vault. To move from one to another, make an encrypted backup (`.rustbackup`) in the old one and restore it in the new one.

**Uninstalling the Microsoft Store version deletes its vault**, together with the automatic backups in its data folder. Choose a backup folder outside the app first, for example under Documents (Settings > Backup).

A forgotten master password cannot be recovered. Create a recovery key (Settings > Security) and back up regularly (Settings > Backup).

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Command palette |
| `Ctrl+Shift+Q` | Quick connect |
| `Ctrl+Shift+K` | Command vault |
| `Ctrl+,` | Settings |
| `Ctrl+S` | Save changes in Properties |
| `Ctrl+D` | Clone the selected item |
| `F2` | Edit the selected item |
| `Ctrl+Shift+W` | Close the active tab |
| `Ctrl+Shift+E` | Go to the other terminal of a split |
| `Ctrl+Shift+F` | Search in the terminal |
| `Ctrl+Shift+S` | Open or close the SFTP panel |
| `Ctrl+C` | Copy the selected text in the terminal; without a selection it interrupts the running command (`Ctrl+Shift+C` only copies) |
| `Ctrl+V`, `Ctrl+Shift+V`, right click | Paste into the terminal |
| `Ctrl` `+` / `-` / `0`, `Ctrl`+wheel | Terminal font size |
| `Esc` | Close the topmost menu, window or search (in the terminal and on a remote desktop it goes to the server) |

Shortcuts and short tips are also in the app under Settings > Help.

## Known limitations

- Embedded RDP plays the sound of the remote computer (Windows only, can be turned off per host or folder), but has no microphone, printer or drive redirection; use the `mstsc.exe` mode if you need them.
- In embedded RDP (IronRDP), files copied on a server stay there. Pasted in another IronRDP tab, they go straight to that server: through the memory of this computer, not over its disk, and without a size limit. Keep the first tab open until then. To paste them on this computer or in a tab with the Windows RDP control, press Download to this PC in the status bar first; the limit there is 4 GB per copy.
- Embedded RDP does not support old TLS versions. When the app detects this on older systems such as Windows 7 and Server 2012, it offers on Windows to open the connection with "Embedded Windows RDP (mstscax)" or `mstsc.exe`. Once the embedded one connects, the app keeps using it for that host.
- Windows renews the certificate it makes for RDP itself about every six months, so RustRemote then asks about that server again. Behind one address with several servers (a remote desktop farm) every change of server gives the warning about a changed certificate; use a certificate from an authority your computers trust there.
- Shares in File Explorer, ping, the port test and Tracert do not go through a jump server, and hosts behind one have no online dot. Windows' own Remote Desktop cannot use Kerberos through it, only NTLM. Two hosts with the same address behind different jump servers count as one when keys are checked.
- When encryption is required for shares, old servers such as Windows Server 2008 R2 cannot be opened, and All shares is not available.
- The IP scanner works with IPv4. It cannot see a host that blocks pings and has none of the chosen ports open, and names appear only if your name server knows them.
- On Ubuntu 24.04 a normal user may not be allowed to send pings. The IP scanner then finds only hosts that answer on one of the chosen ports. This allows pings for all users of the computer: `echo 'net.ipv4.ping_group_range = 0 2147483647' | sudo tee /etc/sysctl.d/60-ping.conf && sudo sysctl --system`
- The import from Proxmox Datacenter Manager was tried with a stand-in so far, not with a real one.
- With an SSH agent, its keys are tried in turn. A server that allows only a few attempts may hang up when the agent holds many; choose the key file for that host then.
- Very old switches whose RSA host key is shorter than 1024 bits are refused; create a new, longer key on the switch.
- After a lost connection, SFTP transfers continue once you reconnect the tab, not after the app was closed. Comparing folders looks only at the two open folders, not into their subfolders.
- SFTP transfers do not carry over permissions and dates; only new files copied from server to server get the permissions of the source. A file that the login may not read cannot be opened with `sudo` either.
- Only terminals can be shown side by side, two at a time, and only SSH tabs can move to a window of their own.
- A command on several hosts does not work with a `sudo` that asks for a password. Network devices give no exit code, errors are recognized by their text.
- For a configuration backup the user must be allowed to read the whole configuration; the `enable` password of Cisco is not entered. FortiGate writes encrypted passwords differently on every read, so a change of nothing but a password is not shown as a difference. Vault backups (`.rustbackup`) hold only the newest complete configuration of each device.
- The daily configuration backup does not run while the app is closed or the vault is locked. It reads each device once a day, so a change that was made and taken back in between does not show. The list of devices and the daily switch are not in vault backups.
- Search and audit see the state of the last backup, not of the device now. Devices often do not write default settings, so "passed" only means that the lines match the rule; it is no proof of security.
- The tools for network devices were tried with simulated devices. On real hardware only the configuration backup was tried so far, on one Huawei switch.
- Before/after and inventory read the answers of Huawei, Juniper, Cisco, FortiGate and Palo Alto. The formats differ between models and versions: what is not recognised is shown as the device wrote it and compared line by line. The readings are not part of vault backups (`.rustbackup`).
- A FortiGate can be asked for a rule about IPv4 with TCP or UDP only, and the interface names have to be typed. Sessions that it speeds up in hardware may not show up in a packet capture.

## Under the hood

### Building from source

Requirements: Rust 1.94+ (MSVC toolchain, "Desktop development with C++" component) and Node.js 20.19+ or 22.12+.

```powershell
npm run setup     # once: dependencies
npm run dev       # development mode
npm run build     # installer (setup.exe)
powershell -ExecutionPolicy Bypass -File scripts\build-portable.ps1 -SkipBuild   # portable zip
powershell -ExecutionPolicy Bypass -File scripts\build-msix.ps1 -SkipBuild       # MSIX for the Microsoft Store
```

The output is under `target\release\bundle\`. `npm run build` raises the patch version by one each time; for a specific version run `node scripts/bump-version.mjs 0.2.0`.

Checks:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
npm --prefix ui run build
npm --prefix ui run check
npm --prefix ui test        # Node.js 22.18+
```

### Troubleshooting

Errors are written to `logs\app.log` in the data directory (up to 5 MB, two older files are kept). Under Settings > Help you can open the log folder and copy the last lines. For a detailed log, start the app with `RUST_LOG`, e.g. `$env:RUST_LOG="rustremote_proto_rdp=debug"; npm run dev`. Passwords and clipboard contents are never logged.

### Project structure

| Path | Contents |
|---|---|
| `crates/core` | Tree, setting inheritance, protocol models |
| `crates/crypto` | Argon2id, AES-256-GCM, operating system keyring |
| `crates/storage` | SQLite vault and the `.rustbackup` format |
| `crates/importer` | mRemoteNG and CSV |
| `crates/proto-ssh` | SSH and SFTP |
| `crates/proto-serial` | Serial ports |
| `crates/proto-rdp` | Embedded RDP, the Windows RDP control (`mstscax`) and `mstsc.exe` |
| `crates/proto-vnc` | VNC |
| `crates/virtualization` | Reading the inventory of Proxmox VE, Proxmox Datacenter Manager, VMware and Nutanix and comparing it with the tree |
| `crates/team` | Format of the shared team lists: signatures, encryption, administrators |
| `src-tauri` | Tauri shell and IPC commands |
| `ui` | React and TypeScript interface |

### CSV format

```csv
name,folder,protocol,host,port,username,password,icon,auto_sftp,ignore_ssl,description,tags
Firewall-01,Production/Network,web,https://192.0.2.1:8443,,admin,,firewall,,true,Firewall management page,firewall
App-01,Staging/Web,ssh,198.51.100.21,22,deploy,,linux,true,,Test application server,web|test
```

A `/` in the `folder` field separates folder levels; several tags are separated by `|`. For a serial port, `protocol` is `serial`, `host` the name of the port (`COM3`) and `port` its speed. If `protocol` is empty or `raw`, the port decides (22 is SSH, 3389 is RDP, 443 is a web page); for other ports you choose in the import window. You can save the sample file from the import screen. Use `.rustbackup` for an encrypted export; passwords written to CSV are plain text.

## Contact

Bugs and ideas: [issues](https://github.com/ahmtozdmr/rustremote/issues), so that others can find them too. Anything else, or if you have no GitHub account: [info@rustremote.app](mailto:info@rustremote.app). Please send no real passwords, vault files or backups.

## Code signing policy

**The packages on GitHub are not signed with a Windows certificate**, so Windows does not know their publisher and [may show a warning](#if-windows-shows-a-warning). The version from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ9T9NL17GG) is signed by Microsoft.

What protects the packages on GitHub:

- **Signature of the developer.** From 0.3.6 on, the app installs an update only if it carries this signature. The key is not on GitHub ([how](docs/releasing.md#signature-for-the-update-inside-the-app)). Windows does not know this signature.
- **Record of origin.** From 0.3.5 on, GitHub keeps a signed record that the packages were built from this repository by [GitHub Actions](.github/workflows/release.yml). [How to check a file](#if-windows-shows-a-warning).
- **Review.** [ahmtozdmr](https://github.com/ahmtozdmr) reviews changes proposed by others before they are merged, and publishes every release by hand.

Privacy: see the [privacy policy](PRIVACY.md) and [what the app does on the network by itself](#what-the-app-does-on-the-network-by-itself).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The libraries used and their licenses are listed under Settings > About.
