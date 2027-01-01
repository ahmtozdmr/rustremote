# Team lists: design and limits

A team list is a set of folders and hosts that several people use and that administrators change and others may propose changes to. This page describes how it is stored and protected, and what it does **not** protect against. The code is in `crates/team` (format, no I/O) and `src-tauri/src/team` (stores and vault). It has not been audited by anyone outside the project; have that done before real passwords of a company go into a list.

## Goals

- Everybody sees the same hosts; a change by an administrator reaches everybody.
- The place of the files (a synced SharePoint library, a network folder, an SFTP server) does not have to be trusted: whoever can only read or write files there can neither read the list nor change it unnoticed.
- Passwords of accounts that exist once per device can be shared with the people who need them, without the program showing them.
- The personal vault and the team data stay apart. Nothing personal gets into a list, and a list cannot make the program use a personal password somewhere else.
- No server program of our own.

## Files

The store only has to list, read and add files. Every save is a **new** file in the folder `liste`; no file is ever overwritten, so two people who save at the same time cannot destroy anything and sync clients never see a conflict.

```text
liste/0000000007-<32 hex digits>.rrteam
      revision   first half of the SHA-256 of the file
istekler/<account or short code>/1766546400-<32 hex digits>.rrask
                                 time       hash
istekler/<account or short code>/1766546400-<32 hex digits>.rruse   (only if the list asks for reports)
```

The program never changes or deletes a file of the store. Requests that are answered or older than 60 days are ignored; whoever looks after the store may delete them.

A file is a signed envelope around encrypted content:

```text
"RRTEAM1\n" | kind | list id | revision | signer's key | signature | encrypted content
```

| What | How |
|---|---|
| Encryption | AES-256-GCM with the random 256-bit key of the list, a random nonce for every file; the fields of the envelope are associated data |
| Signature | Ed25519 (`ed25519-dalek`, strict verification) over the envelope with a context text in front; checked before anything is decrypted |
| Content of a revision | deflate-compressed JSON: name, folders, hosts, how each host is logged in to, the administrators, the members, what was deleted, open conflicts, answers to requests |
| Shared passwords | encrypted once more for the people who may use them, see [Shared passwords](#shared-passwords) |
| Content of a request | the same way of packing: a name and the public key for shared passwords (asking to join), or the changes with a note (a proposal) |

**Versions.** The content says in `needs` which version of the format a program must know to read it: 3 if a folder or host, also a deleted one, has a choice about SSH algorithms (from 0.3.7 on), otherwise 2. A program that knows only older formats does not take the revision over. It says that the list was saved by a newer version and goes on with the last one it could read. The same number is in a proposal. So a team can update one by one until somebody uses a setting that needs the newer version; from then on everybody should have it. What an administrator with an older version saves meanwhile is merged like [two saves at the same time](#two-people-save-at-the-same-time).

The names of the files show how many revisions there are, their size and when they were written. Everything else, also names and addresses of hosts, is encrypted.

## Administrators

The administrators are a chain of signed entries inside the list: the founder first, then every addition and removal, each with the hash of the entry before and signed by somebody who was administrator at that point. The invitation contains a place in that chain. A computer accepts a list only if

1. its signature is valid and from an administrator of the longest chain known,
2. that chain goes through the place in the invitation and through everything seen before,
3. its revision is not older than the invitation.

What a computer has accepted stays accepted. Deleting files, or putting old ones back, therefore never leads to an older list.

If two administrators change the list of administrators at the same moment, two chains exist and each computer stays with the one it saw first. The other change is refused with a message. So do this one at a time; whoever ended up on the wrong side joins again with a new invitation.

## Roles

| Role | How | May |
|---|---|---|
| Reader | has the invitation and its code | see and use the hosts |
| Member | asked to join; an administrator compared the short code by telephone and accepted | also propose changes, if the list allows proposals |
| Administrator | made one by an administrator | change everything, answer requests, restore, invite, use and look at every shared password |

The short code (60 bits) stands for the public signing key of the computer. Names are what people call themselves; the code is what counts. Roles are enforced by signatures: a change that is not signed by an administrator is not accepted by any computer, whatever the program that wrote it. That nobody deletes or withholds files is up to the permissions of the store (below).

A proposal contains the entries before and after. An administrator sees the difference before accepting, is told if the entry has changed since, and signs the new revision with their own key. Until then nobody's list changes. An answer stays in the list for 90 days so that the person sees it.

## Shared passwords

These are for accounts that exist once per device, such as iDRAC or a storage system. Domain accounts are personal and refused here. Every shared login (name, user name, password) is in a **group**; the administrators say which members are in it. Administrators can use every group.

**Keys.** Beside the signing key everybody has an X25519 key pair in their vault. The public half goes out with the request to join, signed with the signing key. The short code compared by telephone stands for the signing key, so it covers this key too: nobody can put a key of their own in somebody's place.

**Encryption.** Inside the content that every reader of the list can open, a password is encrypted again:

```text
password --AES-256-GCM--> under the key of its group ("lock"), bound to list, login, version and lock
lock     --HPKE---------> once for every person who may use the group, bound to list, group, lock and person
```

HPKE is [RFC 9180](https://www.rfc-editor.org/rfc/rfc9180) in base mode with DHKEM(X25519, HKDF-SHA256), HKDF-SHA256 and AES-256-GCM, from the crate `hpke`. Passwords are padded to steps of 64 bytes, so their length does not show. Whoever has the list but is not in the group sees that a login exists, its name, its user name and who changed it when.

**Taking the right away.** When somebody leaves a group or the list, the next save makes a new lock and encrypts the passwords of the group under it. The person never had that key. They may still know the passwords from before, so the program remembers who could know which one, names these logins when a person is removed, and shows the hint until the password is set anew. Changing it on the device is up to the administrators; the program does not do that.

If one administrator removes somebody while another sets a new password, the merged list can carry the new password under the old lock for a short time. The program notices that the locks do not fit the groups, says so, and the next save of an administrator puts it right. The person removed counts as somebody who could know that password.

**Two new passwords at the same time.** One counts, and the login says that another administrator has set a different one.

**Use.** The password is read when a connection is opened and goes into SSH, SFTP, RDP, VNC, the login form of an embedded web page or the opening of a file share. The program does not show it to members and does not copy it. It is not given to `mstsc.exe` or an external browser, also not for administrators, who may look at it. In a web page the field stays dots even if the page has a button to show it, and it is emptied after the login. A password typed into a terminal at a prompt (`sudo`, `enable`) with the button "Send stored password" is taken out of the output for the next ten seconds.

**Offline.** If a computer has not read the list for longer than the list allows (30 days unless an administrator changes it in the settings of the list, 0 = no limit), the shared passwords cannot be used there and are removed from its copy until the list is read again. Administrators are exempt, so that a lost store does not lock everybody out of the devices. The number is saved in the list, so a list keeps the one it was made with. It has nothing to do with the 30 days of the trash.

**Proposals.** A member could propose to give a host a shared login, or to change its address, and so have the password sent to a machine of their own. The administrator sees a warning that names the login and the address before accepting.

**Reports.** A list can ask for reports about who opened which host and when; this is off unless an administrator turns it on, and members see that it is on. The program writes them, signed and encrypted, to the person's folder in `istekler`, a few times a day at most. They depend on the program of the person and are no proof; the logs of the devices are.

## Two people save at the same time

Every revision names the ones it was made from. If two exist side by side, the next computer that reads them merges them, entry by entry, against the newest revision both came from; the next save of an administrator makes that the only one.

- Changes to different entries, or additions, are all kept.
- If both changed the same entry, the newer revision counts and the other version is kept in the list as a conflict until an administrator has chosen.
- If one changed an entry and the other deleted it, it stays, also as a conflict.
- If the common revision is missing in the store, nothing counts as deleted unless it is in the list's trash.

An edit that was begun on an older state is not saved over a newer one: the program says that the entry has changed and shows it.

## Undo

Deleted entries stay in the list's trash for 30 days and can be put back with everything below them. Deleting more than ten hosts asks for their number. Any revision still in the store can be made the current one again; this adds a new revision, and entries that did not exist then go to the trash.

## Invitation

The invitation (`.rrinvite`) contains the key of the list, its place, the fingerprint of the SFTP server's key and the place in the chain of administrators. It contains no password of a device and no login of the SFTP server. It is encrypted with a code of 60 random bits behind Argon2id (64 MiB, 3 passes). File and code should travel in different ways.

## Spare key

The key of an administrator is only on their computer. If the only administrator loses it, nobody can change the list any more. A spare key is made for that day, under Manage, People.

**Why it is not in the backup of the vault.** The `.rustbackup` files are written every day, often to a network folder, are opened with a password of eight characters or more, and are handed on to move hosts to another computer. A stolen one would then give the right to change the list of a whole team and to read its shared passwords, and nobody would notice. So the backup of the vault says nothing about team lists, and the spare key is a file (`.rrkey`) of its own, made once per list and only when somebody asks for it.

**What it is.** Not a copy of the administrator's key but a new pair of keys (signing and shared passwords) that is added to the chain of administrators under a name of its own, "🔑 Spare key (who, when)". So everybody sees that it exists, what it signs carries its name, and it can be removed like any administrator without touching anybody else's key. It is stored in the file only, never in a vault.

**The file** holds what an invitation holds, the two private keys and the name. It holds no hosts, no passwords and no login of the SFTP server. It is sealed like an invitation, but with a code of 120 random bits instead of 60, because it may lie in a drawer for years. The program makes the code and shows it once.

**Using it.** On another computer: Team lists, "Come back with a spare key", file and code, the place of the list with this person's own login there. The program reads the list and signs one new revision with the spare key that makes this computer an administrator with a key of its own. After that the spare key is not needed on this computer, stays valid and is not stored. The file can be old: the list may have moved, and if its server has another key than at that time the program shows a warning and asks. A vault without a master password is refused, as for every administrator.

**Afterwards** the lost computer is still an administrator. Remove it under People. If it was stolen, also change the shared passwords on the devices.

| Somebody has | They can |
|---|---|
| the file without the code | nothing; only the kind of the file can be seen, and the suggested file name contains the name of the list |
| the code without the file | nothing |
| file and code, but no access to the store | nothing with the list; they could read files of the store they got hold of in another way, shared passwords included |
| file, code and an account that can read the store | read everything, shared passwords included |
| file, code and an account that can write to the store | everything an administrator can, until the spare key is removed |

Removing a spare key ends its rights on every computer that reads the new revision, and the shared passwords get new locks. As with an administrator, passwords that were in the list until then may be known, and somebody who can write to the store can go on from an older revision for computers that have not read the removal. So if file and code are gone, remove the key at once, change the shared passwords and close the account that was used.

Removing an administrator does not remove the spare keys they made, and they may have kept the file and the code. The program names these keys when an administrator is removed or made a member. When somebody leaves, remove their spare keys too and make a new one.

A list can have several spare keys. Making a new one does not remove the old one. Versions up to 0.3.0 show a spare key as an ordinary administrator with that name; they can remove it, but not use it.

## On each computer

The list, its key, the own signing key and the login at the SFTP server are entries of the encrypted part of the vault, so the master password protects them and the list is there without a network. An administrator needs a master password, because the signing key is not kept in a vault that opens without one. That key exists only on their computer and is not in the backup of the vault. Have at least two administrators or a [spare key](#spare-key); the program says so while a list has neither.

Team hosts never become part of the personal tree. They are put beside it when it is shown or a connection is opened. Personal backups and exports do not contain them.

## Permissions of the store

The program cannot keep anybody from deleting files. The store has to.

- **SFTP:** the window of the list writes a script for a Linux server that sets up the folders for the named accounts. Administrators add files to `liste` but cannot delete those of others, members only read it, and everybody has a folder in `istekler` that only they and the administrators can open. Everybody needs an account of their own.
- **SharePoint or a network folder:** `liste` is writable for administrators and readable for the team, `istekler` is writable for the team. In a SharePoint library the folder `liste` gets permissions of its own.

Without a writable `istekler` everything works except asking to join and proposing.

## Which login is used

The list says for every host (or folder) **which kind** of login counts. The kinds never stand in for each other; when one is missing, that is an error or a question.

| Kind | Used | If missing |
|---|---|---|
| Own login | what the person stored for this host, else their device password for exactly this address | the program asks |
| Domain account | the person's own entry for that domain | an error that names the domain |
| Shared login | the password of the list, if the person is in its group | an error that names the login |

The default login of the personal tree is never used for a team host. The first two kinds are bound to the address they were used for: if the list gives a host another address, port or protocol, the password is not sent until the person has compared both and agreed.

A domain account opens more than one host, so it is guarded further. RDP with NLA only proves the password to the server. With SSH, SFTP, a web page or RDP without NLA the server itself gets it: before the first time the program shows the address and asks. Over VNC and `http:` pages it is never sent, and an RDP host's management page does not get it either; such hosts need a login of their own or a shared one.

A shared login has no such question: whoever can change the address in the list, an administrator, can read that password anyway.

When hosts are copied into a list, passwords, key files, colours and the default login stay behind. A user name set on a host becomes a suggestion, unless it belongs to a domain.

## What it does not protect against

- **People who may use a shared password.** Hidden means hidden on the screen. The password is on their computer and is sent to the device, so somebody who tries hard enough can get at it: with a debugger, with a server they control, with a small program that echoes what is typed into a terminal. If that is not acceptable for an account, give people accounts of their own on the device instead.
- **Passwords somebody has seen.** Removing a person does not change a password on a device.
- **The offline limit** is a help, not a guarantee. Somebody who keeps a copy of the vault file and knows how can use the passwords in it. Close the VPN and the account first when somebody leaves.
- **Web pages that ask in a window of the browser** (HTTP basic authentication) are not filled in.
- **An administrator.** They can point a host to any address and add other administrators. The question about a changed address is a help against mistakes and against a stolen administrator key, not a proof.
- **People who had access.** Removing a member or an administrator ends their right to propose or change, at once and on every computer that reads the new revision. The key of the list is not changed. With access to the store they can read later revisions too, that is names, addresses and the names of shared logins, not their passwords. Take away their access to the folder or server; for a full cut, found a new list. For an administrator, do this **before** you remove them here: as long as they can write to the store, they can go on from an older revision, and a computer that has not read the removal yet could follow them.
- **A lost spare key together with its code.** See [Spare key](#spare-key).
- **A lost invitation together with its code.** Whoever has both and can reach the store can read the list. They cannot change it.
- **Withheld changes.** Whoever controls the store can delete new files or keep them back. The program cannot tell this from "nothing has changed". The status bar shows when the store was last read, and the window about team lists shows when the list was last changed.
- **Requests that disappear.** Whoever can write to `istekler` can delete requests in it, and everybody who has the key of the list can read a request whose file they can open. A request that never arrives looks like one that was never sent.
- **A store that is filled or emptied.** Everybody keeps the last list they had, but new people cannot join and nothing new arrives. Give write access only to administrators, and keep a backup of the folder.
- **Malware on a computer** that has the vault open.
- **The first look.** An invitation that was forged leads to a forged list. That is why the code is told by telephone and the administrators' short codes can be compared.
