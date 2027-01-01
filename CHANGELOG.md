# Changelog

The English text of every GitHub release comes from this file, see [docs/releasing.md](docs/releasing.md). Newest version first. Texts of versions before 0.2.4 are on the [Releases](https://github.com/ahmtozdmr/rustremote/releases) page.

## 0.3.7-beta.4

### Before you try it
- To go back to 0.3.6 later, use the vault copy that the app makes at the first start; it says where the copy is. If you keep the current vault instead, first turn off **Only up-to-date SSH algorithms**: 0.3.6 does not know this setting and would report a changed vault.
- **Team lists:** set **SSH algorithms** for a host or folder of a team list only when everybody who uses the list has this version, administrators included. 0.3.6 cannot read such a list. It says so and goes on with the last list it could read, without later changes. Lists that do not use this setting work with 0.3.6 as before.

### Fixed
- **Dropping a single file onto the SFTP panel works again on Windows.** Since 0.3.6 it failed with "missing header x-part".

### New
- **Services and logs of a Linux server.** Right-click an SSH host and choose Tools > Services and logs (advanced mode): a window lists its systemd services, those that failed first with one click, starts, stops and restarts them after a question, and reads their logs. Services of the operating system are hidden until you ask for them, and the SSH service cannot be stopped there. It uses `systemctl` and `journalctl` of the server, with `sudo` where your user needs it. Nothing is installed and no port is opened.
- Services that you start, stop or restart, on Windows or Linux servers, are recorded in `logs\services.log` with time, server, account and result, never a password. The file is not encrypted and limited to 1 MB, with two older ones kept.

### Better
- **Services of a Windows server:** the list shows only services that were installed on the server. "Show system services too" brings back those that came with Windows, such as Print Spooler, IIS and DNS.

## 0.3.7-beta.3

### Before you try it
- To go back to 0.3.6 later, use the vault copy that the app makes at the first start; it says where the copy is. If you keep the current vault instead, first turn off **Only up-to-date SSH algorithms**: 0.3.6 does not know this setting and would report a changed vault.
- **Team lists:** set **SSH algorithms** for a host or folder of a team list only when everybody who uses the list has this version, administrators included. 0.3.6 cannot read such a list. It says so and goes on with the last list it could read, without later changes. Lists that do not use this setting work with 0.3.6 as before.

### New
- **Only up-to-date SSH algorithms.** With this setting under Settings > Security (advanced mode), the app refuses SSH devices that offer nothing but outdated algorithms (SHA-1, CBC ciphers) and names the algorithm. An old switch can be allowed under **SSH algorithms** in the properties of the host, or of a folder for every host inside. It counts for everything that connects over SSH: terminal, SFTP, jump servers, port forwarding, Docker, commands on many hosts, configuration backup and team lists on a server. The setting is off by default. Then nothing changes: outdated algorithms are used only when a device offers nothing newer.
- **Services and event log of a Windows server.** Right-click a Windows host and choose Tools > Services and event log (advanced mode): a window lists its services, starts, stops and restarts them after a question, and reads the System and Application logs, without a remote desktop. It needs an administrator of the server and port 445 or 135, and says so when neither answers. Nothing is installed on the server. Windows only. It is new and little tested: please tell us what does not work.
- **The status bar shows which network adapter leads to the host:** cable, Wi-Fi, mobile data or VPN, next to the latency. Point at it for the name of the adapter and this computer's address in that network. It is also there when the connection fails, and behind a jump server it shows the way to the jump server.
- Before you continue without a master password, the first screen now says that anyone who gets the vault file can read the saved passwords.
- There is a contact address now: info@rustremote.app, also under Settings > About. Security reports are welcome there from people without a GitHub account.

### Better
- **Mistyped IP addresses are refused.** `10.8.0.298` can no longer be saved as a host or used in Quick connect, Tracert, the port test, port forwarding, Windows shares or TFTP. Hosts that are stored with such an address stay, and an import names them.
- **Ping and Tracert have a button for the typed address** and say when an IP address is wrong or not complete. Before, it was easy to miss that any address can be typed there.

### Linux
- **The Ubuntu version is no longer a beta.** The `.deb` runs on 22.04 and 24.04. RDP to Windows computers and serial ports are not tested there yet. [What is different from Windows](https://github.com/ahmtozdmr/rustremote#linux).

### Under the hood
- The library for dates and times is now jiff. Its predecessor, chrono, is no longer maintained. Names of backups and logs and all times look as before.

## 0.3.6

### Before you update
- **0.3.5 and older cannot open an encrypted vault.** The app asks before it encrypts the host list of an existing vault. Save a backup before you agree, if you may want to go back. Until then the vault stays as it is.
- **One vault on several computers:** if they open the same vault file, update all of them to 0.3.6 before you agree to the encryption. Shared team lists are separate and can still be opened by 0.3.5, but 0.3.5 does not know the new jump server setting and connects directly.
- **Checking this update:** the app checks the developer's signature from the version after this one. The update to 0.3.6 itself is checked by its SHA-256 value only. To check more, download the package from GitHub and run `gh attestation verify <file> --repo ahmtozdmr/rustremote` ([GitHub CLI](https://cli.github.com/)).

### New: more protection for your data
- **The host list is encrypted.** With a master password, host names, addresses, user names, domain logins, tags, folder bookmarks and known server keys can no longer be read from the vault file. New vaults have this from the start. For an existing vault the app asks once after unlocking; later it is under Settings > Security.
- **Updates need the developer's signature.** Updates inside the app are accepted only with the developer's signature, from the version after this one.
- **Deleted hosts and folders can be restored.** After deleting, press Undo in the bar at the top. For 30 days they are also under main menu > Recently deleted and go back to their folder with their password and settings; there you can also delete them for good.
- **Locking keeps your sessions.** The lock screen covers the app while SSH, RDP, VNC, web tabs, port forwarding and transfers go on behind it; after unlocking you are where you left off. A session that drops meanwhile reconnects only after unlocking. To end everything as before, turn on **Close the sessions when locking** under Settings > Security. There you can also lock together with Windows (Win+L).
- After a lock, Windows Hello asks by itself as soon as you are back: move the mouse, press Enter or return to the window. Before, it needed a click.
- A new vault with a master password locks itself after 15 idle minutes. Existing vaults keep their setting; if it is off, the app offers it once.
- Windows libraries are loaded only from the system folder, not from the folder of the program.
- An mRemoteNG file with more than 64 folders inside each other is refused.
- If the NLA login of an RDP server fails, IronRDP no longer goes on without NLA by itself. **Try without NLA** in the tab does it, and can remember it for the host.
- On an `http:` page, or while any certificate is accepted, a web tab says so. If automatic login is only on in general, it asks once per address before it fills in the password there.
- The status bar shows that a VNC connection is not encrypted.

### New: SFTP queue that survives a lost connection
- Transfers wait in a queue and can be paused, retried and limited in speed. After a lost connection they continue where they stopped as soon as the tab is connected again.
- The SFTP panel opens in the folder the terminal is in (Linux servers), and folders can be bookmarked for one server or for all.
- Right-click a file or folder > **Permissions and owner** changes who may read, write and run it, with `sudo` if your login may not.
- With two panes open, **≠** shows what is only on one side or different. It copies and deletes nothing by itself.

### New: jump server
- **Reach hosts that only an SSH server can reach.** Choose the SSH server under **Jump server** in the properties of a host, or of a folder for every host inside. A double click then opens SSH, SFTP, RDP, VNC and web pages through it by itself, like `ssh -L` but without a port to choose. One login serves all hosts behind the same server, and it ends shortly after the last tab. Commands on many hosts, Docker and the configuration backup use it too. Keys and certificates are checked for the real host, not for `127.0.0.1`.

### New: SSH port forwarding
- Open a web page or database that only an SSH server can reach. Right-click an SSH host > Tools > Forward a port, type the address and port as the server sees them, and use the copied address such as `127.0.0.1:15432` in your browser, database program or an RDP host. Only this computer can use the port.

### New: Docker containers
- Right-click an SSH host and choose Tools > Docker: a window lists its containers, those with a problem first. Their log and a shell open in tabs, restart asks first. Works as root, in the docker group and through sudo; nothing is installed on the server.
- **Log** asks for the last 50, 100, 500, 1000 or your own number of lines, whether new lines keep coming, and whether every line shows its time, as `docker logs -f -t --tail 100` does. The window stays open beside the tabs, and the tabs of one host stand together under its name.

### New: shared clipboard in VNC tabs
- Copy and paste text between this computer and a VNC server, in both directions. Turkish and other characters outside Latin-1 arrive as they are if the server knows the extended clipboard, as TigerVNC does. To an older server they go as the nearest letter (`ş` as `s`), and the tab says so.
- The rules are those of IronRDP: a server hears of what you copy only while its tab is in front, and of copied passwords only when you press Ctrl+V. VNC connections are not encrypted, so the texts are not either. Turn it off under Settings > RDP & VNC, or for one host or folder. Files and pictures are not copied.

### New: beta versions for those who want them
- **Settings > General > Get beta versions too** also offers versions that are still being tried. It is off by default; without it only stable versions are offered, as before. A beta copies your vault before it opens it for the first time. The Microsoft Store has stable versions only.

### Improved
- The host search in the side panel is a framed field and easier to see. What you typed is marked in the results, and the host you pick stays amber in the list until you choose another. The bar that sizes the properties below it is easier to see and to grab.
- Faint text is easier to read in every theme, section headings are bold, and a click anywhere on the Properties heading opens or closes it.
- An RDP tab (IronRDP) no longer gives up when the server reports the sign-in before it shows the desktop. If the server is not ready yet, for example while it installs updates, the tab says so instead of showing a technical message. The same goes for the other RDP errors that had no explanation.
- A server that accepts the connection but then does not answer no longer keeps SSH, VNC, embedded RDP (IronRDP) or the team list waiting without end. The tab says that it did not answer in time.
- If the computer goes off while the master password is being changed, the password from before still opens the vault.

## 0.3.5

### Security first
This version is mainly about protecting your passwords and your list of hosts:
- **The vault notices tampering.** If somebody changes its hosts, trusted server keys or security settings in the file without knowing the master password, it stays locked, shows what is different and opens only if you accept it. This needs a master password.
- **Passwords go only where they belong.** The default password goes only with the default user name. Before your domain password goes to a server of a team list itself for the first time (SSH, SFTP, web, RDP without NLA), you are shown the address and asked; it is never sent over VNC or http.
- **Copied passwords are guarded.** With IronRDP a server hears of what you copy only while its tab is in front, and of copied passwords only when you press Ctrl+V. The clipboard shared with RDP servers can be turned off, for all hosts or for one. Recovery keys and invitation codes are copied like passwords: they stay out of the clipboard history and are cleared after 30 seconds.
- **Locking leaves less behind.** Locking the vault or closing the app also clears a password copied from the app and the login stored in Windows for `mstsc.exe`. A login you had stored there yourself comes back.
- **A recovery key works once** and ends with the master password it was made for. Without a master password none can be created.
- **No master password is now hard to miss.** The status bar shows it in amber; a click leads to where you set one.
- **You can check where a package comes from:** `gh attestation verify <file> --repo ahmtozdmr/rustremote` shows that GitHub built it from this repository.
- **Restoring a backup asks first:** external programs in it and security settings it would loosen are shown and taken over only if you agree.

### Before you update
- Save a backup first (Settings > Backup).
- **If you have a recovery key, renew it** (Settings > Security) if you have changed the master password since you created it, or set one later. The app shows a note there.
- If you go back to 0.3.4 and change hosts there, 0.3.5 lists these changes once when you unlock the vault and asks whether to accept them.
- The default password now goes only with the default user name. A host or quick connection with another user name and no password of its own asks for one. A default password without a user name still counts for everyone.

### More on security
- If the certificate check for RDP is off, IronRDP no longer tries again without NLA. If an old server needs that, turn NLA off for this host.
- Automatic web logins check the address once more before they fill in the form, web tabs cannot open the app's own page, and a connection that comes up while the vault is being locked is closed.
- VNC: no copy of the password stays in memory after the login.
- Clusters of a Proxmox Datacenter Manager: a certificate Windows does not trust is accepted only by you, once per cluster, before a login is sent.
- External tools: an address with characters that no address has, or a user name or domain with characters a command line could run, is refused.
- Saving a file with sudo, copying between SMB shares and files from an RDP server are checked once more at the moment of writing. Session logs show what the terminal showed.
- Files that ask for an unreasonable amount of memory or time are refused. Names in exported CSV files cannot act as Excel formulas.
- Linux: only you can read the app's data folder, logs, backups and exports.

### New: languages
- The app now also speaks German, Spanish and French (beta): Settings > General > Language. The texts have not been read by native speakers yet; tell us about mistakes. `setup.exe` asks for the language at the first installation.
- The Turkish and English texts were gone through and made uniform.

### New: duplicate hosts
- Main menu > Tools > **Duplicate hosts** lists entries with the same address, protocol and port side by side, with their folder, user name and whether they have a password of their own. Click a name to show it in the list. Nothing is deleted by itself.

### New: password generator
- Makes a password for a new user, for example. It is in the **Tools** panel, beside the open session, and in Ctrl+K: choose the length and the kinds of characters, look-alikes such as 0 and O are left out. It is saved nowhere, and a copied password is cleared from the clipboard after 30 seconds.

### New: general settings for web pages
- Settings > General: accept invalid certificates of web pages, and log in to web pages automatically, for every web host without a choice of its own. Both are off at first. The default login and domain logins are not sent by the general setting; for those, turn it on for the host or its folder.

### Improved
- While a large file is copied with IronRDP, mouse, keyboard and picture go first. Until now the remote desktop could stand still for seconds on a slow connection.
- A certificate you accept for an RDP server on port 3389 counts for all three RDP modes: Windows' own client no longer asks about it again. It is entered for your Windows user, as if you had ticked "Don't ask me again" there. When the server shows another certificate, you are asked again.
- The settings stay open after **Save**, for the next change.
- Settings > About has a link to the website, https://rustremote.app.
- A failed RDP connection now says in a few words what happened and what to try, in both embedded modes: a wrong login, a password that has to be changed, a locked account, no right to use Remote Desktop, an unreachable domain controller (NLA), licences, certificates and the network. **Copy** takes the explanation and the technical text together. Settings > Help explains the messages Windows itself shows with mstsc.exe.
- `.\user` signs in with an account of the server itself also when the host or its folder has a domain.
- When a session has dropped and the server then refuses the login, RustRemote stops reconnecting, so the account does not get locked.
- Settings > RDP & VNC explains under the default RDP mode what each mode is good for (Windows).
- Team lists are no longer shown to people who use RustRemote alone: not in the main menu, the bar on the left or the menu of a folder. Whoever has a team list sees everything as before. Switch them on with Settings > General > Show team lists; Ctrl+K finds them in any case.
- An open VNC tab no longer keeps one processor core busy.
- Linux: the IP scanner says when the system does not let it ping, because hosts that answer only to a ping are then missing from the list.

## 0.3.4

### Before you update
- Save a backup first (Settings > Backup).

### New: IP scanner
- Scan one subnet such as `192.168.1.x`, at most 256 addresses at a time, see which hosts answer with their name and open ports, and add the ones you pick to a folder. Open it with **+** above the list. Scan only networks you are allowed to scan.
- The port test names the usual service of an open port.

### New: import from Proxmox Datacenter Manager
- Choose Proxmox and give the address with port 8443: that is how a Datacenter Manager is recognised. All clusters it manages are shown in one list, each in a folder of its own. It does not pass on addresses from the guest agent; these are read from each cluster with a read-only login of its own.
- It was tried with a stand-in, not yet with a real Datacenter Manager. It only reads.

### Improved
- Machines can be given another name while they are imported, from every system. A later import keeps that name.
- The key of an open vault is kept in a page of memory that Windows does not write to the page file. If Windows refuses this, the vault opens as before and the app log says so. Thanks to Morteza Shojaei ([#3](https://github.com/ahmtozdmr/rustremote/pull/3)).
- The version number moved from the title bar to the start page, under the logo. It is also under Settings > About.

## 0.3.3

### Before you update
- Save a backup first (Settings > Backup).
- RustRemote now asks before it trusts a new SSH server or an RDP certificate this computer cannot verify, also in existing installations. Most Windows servers use a certificate they made themselves, so expect the question once for each of them. Servers whose SSH key is already known are not asked about again. Settings > Security turns either question off.

### New: copy between two servers (SMB)
- Copy files and folders between the Windows shares of two connected servers in a window with two panes: right-click a connected host, **Open in File Explorer (SMB) > Copy to another server**. Nothing is saved on this computer, and the status bar shows the progress.
- Settings > Shares (SMB): switch Windows shares off, or require encryption for the shares RustRemote opens.
- The shares of a host can be used only after you connect to the host with RDP or VNC.

### New: server identity
- Embedded RDP checks the server's certificate before the password is sent.
- Jobs on many hosts ask about all new SSH servers in one list instead of accepting them silently.

### Improved
- Importing virtual machines (vCenter, ESXi, Nutanix, Proxmox VE) is easier to find: under **+** above the list, in the main menu also in basic mode, and in the right-click menu of a web host or its tab.
- The port test accepts ranges such as `8000-8010`, as the README and the help already said.

### Fixes
- RDP with `mstsc.exe`: the password no longer appears for a moment on the command line of a Windows tool, where other programs on the PC could read it.
- An open web tab stays visible under menus and searches instead of turning black (Windows).

## 0.3.2

A small version with fixes. Everyone who uses embedded RDP (IronRDP) should install it.

### Before you update
- From 0.3.0 or 0.3.1 click the new version in the status bar. If that does not work, run the setup.exe or unpack the portable zip as before, and please report it.

### Fixes
- RustRemote could close by itself while an embedded RDP tab (IronRDP) was open, more likely with several of them: two parts of the program read the clipboard at the same moment. They now take turns. All earlier versions have this fault. If it still happens, please report it.
- Embedded Windows RDP could not be opened while a web tab was open. 0.3.0 and 0.3.1 have this fault too.
- Windows Hello: the settings now say beforehand that Windows asks more than once and that every question has to be confirmed. If you cancel one, the app log says which.
- Choosing a host in the search box goes straight to it in the list on the left. The whole list no longer slides past, and it does not move at all if the host is already in view.
- In `Ctrl+K` and in the search box a mouse pointer that was only resting over the list could choose another host, so that `Enter` opened the wrong one. A row is now chosen only when the mouse really moves.
- Quick connect has separate fields for the host name or IP and for the user name, so a domain login such as `name@company.local` can be used. Typing `user@host:port` still works. It is now at the top of the tools panel.
- Linux (beta): after a refused RDP connection the app no longer offers `mstsc.exe`, which does not exist there.

## 0.3.1

### Before you update
- Save a backup first (Settings > Backup).
- This is the first version that 0.3.0 can install by itself: click the new version in the status bar. If that does not work, run the setup.exe or unpack the portable zip as before, and please report it.
- The online status of hosts is no longer checked automatically, also in existing installations. Settings > General switches it on again.

### New: basic and advanced mode
- New installations start in basic mode, with shorter settings, menus and host forms. **Basic / Advanced** at the top left of the settings window shows everything; it is in the main menu too.
- If you update, nothing changes: you stay in advanced mode until you choose otherwise.
- Basic mode switches nothing off. What is running goes on, settings you have changed stay visible, and `Ctrl+K` still finds a hidden tool by its name.

### New: Linux (beta)
- A `.deb` package for Ubuntu 22.04 and 24.04. It was tried on a virtual screen only, with Linux test servers; RDP to Windows, serial ports and real desktops still need tests. [How to install it, and what is different from Windows](https://github.com/ahmtozdmr/rustremote#linux-beta).

### New: vault and backup
- The vault can be opened with Windows Hello (face, fingerprint or PIN). Off by default, Settings > Security. Whoever knows your Windows PIN can then open the vault too; the master password is asked for every 14 days.
- The encrypted backup now holds the app settings too, such as look, theme and terminal. When you restore it, you choose whether to take them over. Older backups work as before.
- Creating a recovery code now asks for the master password.

### New: network devices
- Configuration backup has a list like the ping window: add switches, firewalls or whole folders by search, press **Back up** and see the last result of each device. The list stays.
- With one switch, the list is also read once a day while RustRemote is open. Changed lines are listed by day, and the status bar says how many devices changed. Off by default.
- Tracert runs inside RustRemote instead of a command window: hops appear as they answer, with address, name and times, also for an address that is not saved. The result can be copied. IPv4 only.
- Ping window: a host can be paused without taking it out of the list, one by one or all at once. The pause counts neither as an outage nor as loss.

### New: command vault
- Ready-made commands can be run and copied without adding them first. Every command has a copy button, for a remote desktop or any other window.
- 50 commands for Windows Server instead of 17; they come first when a remote desktop is in front. 617 ready-made commands in all.
- The window for a command on several hosts has a list of commands that can be searched.

### New: files and session logs
- Files copied in an embedded RDP session (IronRDP) are no longer downloaded right away. Paste them in another IronRDP tab and they go straight to that server, without the disk of this computer. For a paste on this computer, press **Download to this PC** in the status bar first.
- The status bar shows RDP and SFTP file copies from every tab, and when files are ready to paste.
- Session logs: every device has a folder of its own, and a log begins with the name, IP address, port, user and start time.
- Logs that start by themselves have limits (Settings > SSH / Logging): a full file goes on in a new one after 10 MB or 100,000 lines, and beyond 1000 MB altogether the oldest are deleted. Logs you started by hand and logs of earlier versions are never deleted.

### New: import
- Virtual machines and hosts from VMware (vCenter or a single ESXi host) and Nutanix (Prism Central or Prism Element), in the same window as Proxmox. A login that may only read is enough.
- RAW hosts from mRemoteNG and CSV rows without a protocol: the port decides (22 is SSH, 3389 is RDP). For other ports you choose in the import window, for all at once or port by port.

### New: teams
- A spare key for the administrator of a team list: a file and a code that make a new computer administrator of the list when the old one is lost. The window says when a list has only one administrator and no spare key.

### Changes
- Large host lists: a host is checked when you select it, folders and the start page check all their hosts on request, and networks that do not answer, such as those behind a closed VPN, are left alone after a few hosts. "Collapse all" is fast with thousands of hosts.
- Every window inside the app can be moved by its title, for example to see the terminal behind it.
- Clone is back in the right-click menu of a host. Web hosts no longer offer Windows shares.
- The password window opens with the password hidden; an eye button shows it, and it can be copied without showing it.
- `Ctrl+K` no longer shows the description of a host, but still finds hosts by it.
- Signing out or disconnecting inside a remote desktop closes its tab; before, the embedded viewer connected again. It also stays away when the same account signs in elsewhere. A lost connection or a restart of the server still reconnects.

### Good to know
- The import from VMware was tried with a simulator and the one from Nutanix with a stand-in, not yet with real servers. Both only read.
- The tools for network devices were tried with simulated devices. On real hardware only the configuration backup was tried so far, on one Huawei switch. Start the daily backup with one device.
- If you go back to 0.3.0, it does not know the limits for logs and does not list the logs in the new device folders. The files stay.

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
