# Releasing

## With GitHub Actions

1. Write the text of the new version at the top of [CHANGELOG.md](../CHANGELOG.md), under `## X.Y.Z`, and the shorter text for the Microsoft Store in [whats-new.md](../packaging/msix/whats-new.md).
2. Set the version, commit, tag and push:

   ```powershell
   node scripts/bump-version.mjs X.Y.Z
   node scripts/release-notes.mjs X.Y.Z     # shows the release text, or what is missing
   node scripts/store-submit.mjs check X.Y.Z
   git commit -am "Version X.Y.Z"
   git tag vX.Y.Z
   git push origin main vX.Y.Z
   ```

3. The workflow [release.yml](../.github/workflows/release.yml) tests, builds the installer, the portable package and [the Ubuntu package](#the-ubuntu-package-beta) and creates a **draft** release. Only people with write access see a draft.
4. Download and try the packages from the draft, then press **Publish release**. The app reports a new version only after that.

The app installs updates by itself, so these things must stay as they are:

- The file names `RustRemote_X.Y.Z_x64-setup.exe` and `RustRemote-Portable-X.Y.Z-x64.zip`, and the tag `X.Y.Z` or `vX.Y.Z`.
- The contents of the portable zip: one folder with `rustremote.exe`, `portable.flag`, `README.txt` and `data\.keep`. With any other file in it, older versions show the download page instead.
- The trial start (`answer_trial` in `src-tauri/src/self_update.rs`): older versions start the new program once with it before they install it.
- Do not exchange a file of a published release. Publish a new version instead.

Paste the release text with its Markdown marks (`###`, `-`); the app shows them as headings and lists.

Publishing also starts the update in the Microsoft Store, once that is set up: [microsoft-store.md](microsoft-store.md). Until then, upload the MSIX in Partner Center by hand; it is attached to the workflow run as `microsoft-store`.

**Trying the workflow:** Actions > Release > Run workflow tests and builds the chosen branch without creating a release.

**If something fails:** no draft is created. Fix it, then delete the tag (`git push origin :vX.Y.Z` and `git tag -d vX.Y.Z`) and tag the new commit. Do this only while the version is not published.

`npm run build` still raises the version by itself. Do not use it between steps 2 and 3.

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

## The Ubuntu package (beta)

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

## Code signing

The packages are not signed yet. The workflow signs them with [SignPath](https://signpath.org/) as soon as it is set up; until then it skips that step. What is left to do is in [code-signing.md](code-signing.md).
