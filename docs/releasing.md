# Releasing

## With GitHub Actions

1. Write the text of the new version at the top of [CHANGELOG.md](../CHANGELOG.md), under `## X.Y.Z`, and the shorter text for the Microsoft Store in [whats-new.md](../packaging/msix/whats-new.md). The Turkish text there is also added below the English one on the release page.
2. Set the version, commit, tag and push:

   ```powershell
   node scripts/bump-version.mjs X.Y.Z
   node scripts/release-notes.mjs X.Y.Z     # shows the release text, or what is missing
   node scripts/store-submit.mjs check X.Y.Z
   node scripts/library-versions.mjs        # writes the library versions into both README files
   git commit -am "Version X.Y.Z"
   git tag vX.Y.Z
   git push origin main vX.Y.Z
   ```

   When a library version has changed, or a part came or went that handles connections, passwords or the vault, read ["What it is built on"](../README.md#what-it-is-built-on) once more in both README files: is every sentence still true?

3. The workflow [release.yml](../.github/workflows/release.yml) tests, builds the installer, the portable package and [the Ubuntu package](#the-ubuntu-package) and creates a **draft** release. Only people with write access see a draft.
4. Look at the [security checks](security-checks.md) of the commit on the **Actions** page. Download and try the packages from the draft, [sign them](#signature-for-the-update-inside-the-app), then press **Publish release**. The app reports a new version only after that.

The app installs updates by itself, so these things must stay as they are:

- The file names `RustRemote_X.Y.Z_x64-setup.exe` and `RustRemote-Portable-X.Y.Z-x64.zip`, and the tag `X.Y.Z` or `vX.Y.Z` (for a beta `X.Y.Z-beta.N`).
- The contents of the portable zip: one folder with `rustremote.exe`, `portable.flag`, `README.txt` and `data\.keep`. With any other file in it, older versions show the download page instead.
- The trial start (`answer_trial` in `src-tauri/src/self_update.rs`): older versions start the new program once with it before they install it.
- The name and lines of `RustRemote_X.Y.Z_signatures.txt`, and the text that is signed (`signed_text` in `crates/core/src/update.rs`).
- Do not exchange a file of a published release. Publish a new version instead.

Paste the release text with its Markdown marks (`###`, `-`); the app shows them as headings and lists.

Publishing also starts the update in the Microsoft Store, once that is set up: [microsoft-store.md](microsoft-store.md). Until then, upload the MSIX in Partner Center by hand; it is attached to the workflow run as `microsoft-store`.

**Trying the workflow:** Actions > Release > Run workflow tests and builds the chosen branch without creating a release.

**If something fails:** no draft is created. Fix it, then delete the tag (`git push origin :vX.Y.Z` and `git tag -d vX.Y.Z`) and tag the new commit. Do this only while the version is not published.

`npm run build` still raises the version by itself. Do not use it between steps 2 and 3.

## Betas

A beta has the version `X.Y.Z-beta.N` (`0.3.7-beta.1`) and is a **pre-release** on GitHub. Only copies with **Settings > General > Get beta versions too** are told about it. This switch is off by default and exists from 0.3.6 on; older versions never see a pre-release.

It is made like any release: a section `## X.Y.Z-beta.N` in [CHANGELOG.md](../CHANGELOG.md) and one with `### tr-tr` in [whats-new.md](../packaging/msix/whats-new.md), `node scripts/bump-version.mjs X.Y.Z-beta.N`, then a commit and the tag. Then:

- The workflow marks the draft as a pre-release. Leave **Set as a pre-release** ticked when you publish it. Without it the app offers the beta to nobody, and until it is ticked again nobody can find the stable version through **Check for updates** either.
- [Sign the packages](#signature-for-the-update-inside-the-app) as always.
- The Microsoft Store gets nothing: the workflow builds no MSIX, and `store.yml` and `store-submit.mjs` refuse a beta.
- For the stable version, write the text for people who come from the last stable one and remove the sections of its betas.

What the app does:

- `0.3.7-beta.1` < `0.3.7-beta.2` < `0.3.7`. Whoever uses a beta gets the stable version after it, also with the switch off. The app never goes back to an older version by itself.
- Before a beta opens a vault for the first time, it copies the vault file to `rustremote-before-X.Y.Z-beta.N.db` beside it and says so. The last two copies are kept, for 30 days at most (`src-tauri/src/beta.rs`). To go back to it by hand, `rustremote.db-wal` and `rustremote.db-shm` must go together with `rustremote.db`, or their contents are read into the copy.
- In the `.deb` the version is `X.Y.Z~beta.N`, or apt would take the beta for newer than the stable version (`scripts/beta-deb.sh`).

If a beta changes how the vault is stored so that the stable version cannot open it, write that at the top of its text.

## Signature for the update inside the app

GitHub's checksum shows that a download is the file on the release page, not who put it there. With a signature, somebody who gets into the GitHub account still cannot send an update to the installed copies. This is not [code signing](#code-signing): Windows does not know this signature.

**Status: active from 0.3.6 on.** 0.3.6 is built with the key in [update-keys.txt](../packaging/signing/update-keys.txt) and installs only signed versions. So 0.3.7 and **every** version after it must be signed; signing 0.3.6 as well is a good rehearsal, 0.3.5 does not ask for it.

Switch it on, once:

1. `node scripts/update-signature.mjs new-key` writes the private key to `rustremote-update.key` in your user folder and adds the public key to `update-keys.txt`.
2. Copy the private key to a place away from this computer, such as a password manager or a USB stick. **If it is lost, installed copies refuse every later update** and everybody has to download the next version by hand.
3. Commit `update-keys.txt`. The first version built with it is still installed by older versions without a signature; from then on **every** release needs one.

For each release, before you publish the draft:

1. Download all packages of the draft into an empty folder and try them.
2. `node scripts/update-signature.mjs sign <folder>` writes `RustRemote_X.Y.Z_signatures.txt` there.
3. Add this file to the draft. If you forget it, the app refuses the update and says why; adding the file later repairs that.

Never store the private key on GitHub, not even as a secret: somebody who takes over the account could then sign as well.

If the computer is lost, go on with the copy of the key. If it is stolen, add a new key, release a version signed with the old one that knows both, and remove the old key in the version after it.

A second key can be added with `new-key <other file>`; the app accepts either. Add a new one a version before you stop using the old one.

## Languages

English and Turkish must be complete: `npm --prefix ui run check` fails otherwise. German, Spanish and French may lag behind: a missing text is shown in English, and the check lists what is missing or older than the English text. Before a release:

1. `npm --prefix ui run check -- --release` fails while anything is left to translate.
2. Translate it in `ui/src/i18n/<language>.ts`, and names of ready-made commands in `ui/src/data/packs.<language>.json`.
3. `npm --prefix ui run check -- --accept` remembers the English texts as translated (`ui/scripts/i18n-source.json`). Run it only when every language is done.

A text with a number writes both forms: `{n} {n|file|files}`. Turkish needs only one.

All languages are part of the app. English and Turkish are always loaded, any other language only when it is chosen, from files of its own. `beta: true` in `LOCALES` shows "(beta)" behind its name; remove it once a native speaker has read the texts.

`setup.exe` asks for the language at the first installation and the app starts in it (`src-tauri/src/setup_language.rs`). Store and portable copies start in the language of Windows, or in English. The language saved in the settings always wins.

A new language needs:

- the dictionary `ui/src/i18n/<language>.ts` and the command names `ui/src/data/packs.<language>.json`, both named in `LOCALES` (`ui/src/i18n/index.ts`),
- the words of the session log (`LogWords` in `src-tauri/src/session_log.rs`),
- the installer: `nsis > languages` in `tauri.conf.json`, two texts in `src-tauri/nsis/upgrade.nsh` and its Windows language id in `setup_language.rs`.

## The Ubuntu package

The workflow builds the `.deb` in a container with Ubuntu 22.04 (a package built on 24.04 does not start on 22.04), installs it there and starts it once on a virtual screen (`scripts/check-deb.sh`). That shows that it starts, not that connections work: install and open it on Ubuntu 22.04 and 24.04 before you publish.

To build it by hand on Ubuntu 22.04:

```bash
npm run setup
npx tauri build --bundles deb
```

Keep the file name `RustRemote_X.Y.Z_amd64.deb`: the update notice on Linux links to the `.deb` of the release.

## On your own computer

`npm run build`, then `scripts\build-portable.ps1 -SkipBuild`, as described in the [README](../README.md#building-from-source).

Publish the release on GitHub with the tag `X.Y.Z`, `setup.exe`, the portable zip and the `.deb` file. The workflow starts on the new tag, sees that the release exists and ends without building anything.

## Record of origin

The workflow lets GitHub sign a record that the packages were built from this repository, by this workflow, from this commit ([artifact attestations](https://docs.github.com/en/actions/security-guides/using-artifact-attestations-to-establish-provenance-for-builds)). Check a package with `gh attestation verify <file> --repo ahmtozdmr/rustremote`. It costs nothing and needs no setup. It is not code signing: Windows does not know it, and the app does not check it. If the step fails, the release goes on and the summary of the run says so. Packages built by hand have no record.

## Code signing

The packages on GitHub are not signed with a Windows certificate. The workflow has a step for [SignPath](https://signpath.org/) and skips it as long as that is not set up. What it would need is in [code-signing.md](code-signing.md).
