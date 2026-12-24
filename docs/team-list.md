# Team lists: design and limits

A team list is a set of folders and hosts that several people use and that administrators change and others may propose changes to. This page describes how it is stored and protected, and what it does **not** protect against. The code is in `crates/team` (format, no I/O) and `src-tauri/src/team` (stores and vault). It has not been audited by anyone outside the project.

## Goals

- Everybody sees the same hosts; a change by an administrator reaches everybody.
- The place of the files (a synced SharePoint library, a network folder, an SFTP server) does not have to be trusted: whoever can only read or write files there can neither read the list nor change it unnoticed.
- The personal vault and the team data stay apart. Nothing personal gets into a list, and a list cannot make the program use a personal password somewhere else.
- No server program of our own.

## Files

The store only has to list, read and add files. Every save is a **new** file in the folder `liste`; no file is ever overwritten, so two people who save at the same time cannot destroy anything and sync clients never see a conflict.

```text
liste/0000000007-<32 hex digits>.rrteam
      revision   first half of the SHA-256 of the file
istekler/<account or short code>/1766546400-<32 hex digits>.rrask
                                 time       hash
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
| Content of a request | the same way of packing: a name (asking to join) or the changes with a note (a proposal) |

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
| Administrator | made one by an administrator | change everything, answer requests, restore, invite |

The short code (60 bits) stands for the public signing key of the computer. Names are what people call themselves; the code is what counts. Roles are enforced by signatures: a change that is not signed by an administrator is not accepted by any computer, whatever the program that wrote it. That nobody deletes or withholds files is up to the permissions of the store (below).

A proposal contains the entries before and after. An administrator sees the difference before accepting, is told if the entry has changed since, and signs the new revision with their own key. Until then nobody's list changes. An answer stays in the list for 90 days so that the person sees it.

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

## On each computer

The list, its key, the own signing key and the login at the SFTP server are entries of the encrypted part of the vault, so the master password protects them and the list is there without a network. An administrator needs a master password, because the signing key is not kept in a vault that opens without one.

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

The default login of the personal tree is never used for a team host. Both kinds are bound to the address they were used for: if the list gives a host another address, port or protocol, the password is not sent until the person has compared both and agreed.

When hosts are copied into a list, passwords, key files, colours and the default login stay behind. A user name set on a host becomes a suggestion, unless it belongs to a domain.

## What it does not protect against

- **An administrator.** They can point a host to any address and add other administrators. The question about a changed address is a help against mistakes and against a stolen administrator key, not a proof.
- **People who had access.** Removing a member or an administrator ends their right to propose or change, at once and on every computer that reads the new revision. The key of the list is not changed. With access to the store they can read later revisions too, that is names and addresses, not passwords. Take away their access to the folder or server; for a full cut, found a new list.
- **A lost invitation together with its code.** Whoever has both and can reach the store can read the list. They cannot change it.
- **Withheld changes.** Whoever controls the store can delete new files or keep them back. The program cannot tell this from "nothing has changed". The status bar shows when the store was last read, and the window about team lists shows when the list was last changed.
- **Requests that disappear.** Whoever can write to `istekler` can delete requests in it, and everybody who has the key of the list can read a request whose file they can open. A request that never arrives looks like one that was never sent.
- **A store that is filled or emptied.** Everybody keeps the last list they had, but new people cannot join and nothing new arrives. Give write access only to administrators, and keep a backup of the folder.
- **Malware on a computer** that has the vault open.
- **The first look.** An invitation that was forged leads to a forged list. That is why the code is told by telephone and the administrators' short codes can be compared.
