# Privacy policy

English | [Türkçe](PRIVACY.tr.md)

Last updated: 31 December 2026

RustRemote is an open source remote connection manager for Windows. It has no account, no advertising, no analytics and no server of its own. **The developer receives no data from the app.**

## What stays on your computer

- The connections you create or import: names, addresses, user names, settings and passwords.
- Configurations of network devices that you back up, encrypted. They need a master password.
- What you read from network devices for the inventory and before or after a change, and your own audit rules, encrypted.
- Your configuration templates and external tools, encrypted like the passwords.
- A copy of the team lists you create or join, encrypted.
- Your commands, recent connections, SSH host key fingerprints and app settings.
- An app log for troubleshooting. It can contain host names and addresses, but no passwords. It is never sent anywhere by the app.
- Browser profiles with the cookies of web pages you open in tabs, and temporary files of remote desktop sessions.
- SSH session logs and backups, only if you turn them on.

Passwords are encrypted with AES-256-GCM; the key is derived from your master password. If you choose to use the app without a master password, the key is part of the app and the passwords are not protected from someone who has the file. With a master password, names, addresses and user names of connections are encrypted as well; a vault made by version 0.3.5 or older is converted after you agree. The details are in the [security section](README.md#security).

## What the app sends, and to whom

- **To the servers you connect to:** what the connection needs, such as your user name and password for that server.
- **To the hosts in your list:** a TCP connection, and a ping if there is no answer, to see whether they are online: when you click a host or ask for a check. For the hosts on screen it also happens by itself if you turn that on under Settings > General.
- **To the switches and firewalls you choose for the daily configuration backup:** an SSH login with the stored user name and password and one reading command, once a day while the app and the vault are open. A device that was not reached is tried again every hour. Off until you turn it on.
- **To hosts you monitor:** a ping every few seconds, or a TCP connection if there is no answer, only while live monitoring runs.
- **When you start a Tracert:** pings towards the host you chose, which the routers on the way answer. The name server of your computer is asked for the names of their addresses.
- **To one device you name:** the files of the folder you choose, unencrypted over TFTP, only while the temporary file server is open.
- **To the place of your team list,** if you use one: a folder or SFTP server that your team chooses. The list there holds hosts, the names of administrators and members and, if administrators add them, shared passwords. It is encrypted and signed before it is written, your own passwords are never in it. If an administrator turns on the report of connections, the app writes there which hosts of the list you connected to and when; the app tells you that this is on.
- **To GitHub:** a request for the newest version, at most once a day. GitHub sees your IP address and the app version ([GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement)). Settings > General turns this off. If you agree to an update, the app downloads the new version from GitHub. The version from the Microsoft Store does not make these requests; it asks the Microsoft Store through Windows at startup, and the same setting turns that off.

The interface uses Microsoft Edge WebView2, a part of Windows, which has its own [privacy statement](https://privacy.microsoft.com/privacystatement). If you install from the Microsoft Store, Microsoft processes data about the installation under the same statement and can show the developer statistics such as the number of installations and crash reports.

## Deleting your data

You can delete single connections and passwords in the app. Uninstalling the Microsoft Store version deletes its data folder with the vault. For other versions, delete the [data folder](README.md#where-data-is-stored) yourself. Backups, logs and exports you saved elsewhere stay until you delete them.

## Changes and contact

Changes to this policy are published on this page, and its history is public. Please ask questions in an [issue](https://github.com/ahmtozdmr/rustremote/issues) or by email to [info@rustremote.app](mailto:info@rustremote.app), without passwords or real addresses.
