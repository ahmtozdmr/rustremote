# Security checks

GitHub runs these by itself. They find known problems and typical mistakes; they do not replace reading the code or an independent audit.

| Check | Looks at | Fails when | File |
|---|---|---|---|
| **Rust libraries** (`cargo audit`) | `Cargo.lock` against the [RustSec](https://rustsec.org/) list | a library has a known hole. Unmaintained or unsound ones are only listed. | [security.yml](../.github/workflows/security.yml) |
| **npm libraries** (`npm audit`) | both `package-lock.json` files | a library in the app has a known hole, or a build tool one rated high or critical | security.yml |
| **Leaked keys and passwords** (`gitleaks`) | the whole history | something looks like a key, token or password | security.yml |
| **CodeQL** | Rust (as built for Windows), the interface, the workflows; not the tests | never because of a finding; findings are listed under **Security and quality > Code scanning**, visible only with write access | [codeql.yml](../.github/workflows/codeql.yml) |

They run on every push to a branch and on pull requests. Libraries and history are also checked every day, because a library can become unsafe without a change here, and CodeQL runs every Monday. GitHub pauses the timed runs after 60 days without a change in the repository.

A failed check does not stop [release.yml](../.github/workflows/release.yml). Look at the **Actions** page before you publish a draft.

Three more checks do not run by themselves on every push:

- **System libraries:** the test `src-tauri/tests/system_libraries.rs` runs with the tests of a release. It fails if `rustremote.exe` would load a Windows library from its own folder instead of System32.
- **Library versions in the README files:** `node scripts/library-versions.mjs --check` compares them with `Cargo.lock` and `ui/package-lock.json`. It is part of a release and stops it when a number is out of date.
- **Broken files and answers:** see [fuzz/README.md](../fuzz/README.md), started by hand.

## Settings on GitHub

- **Settings > Advanced Security > Private vulnerability reporting: Enable.** The link in [SECURITY.md](../SECURITY.md) works only then.
- **Code scanning > CodeQL analysis:** do not choose "Default setup". GitHub then refuses the results of codeql.yml.

## When a check fails

- **A library:** `cargo update -p NAME` or `npm --prefix ui audit fix`, then test and release. If there is no fixed version and the hole does not concern the app, write its number with the reason in `.cargo/audit.toml` (`[advisories]`, `ignore = [...]`).
- **A key or password:** first make it invalid where it is used. It is public from the moment it was pushed, and removing it from the code does not help. For a false alarm, put the `Fingerprint` from the log in `.gitleaksignore`. It names one commit; for a text that comes back in new commits, allow the text in `.gitleaks.toml`.
- **CodeQL:** open the finding. Fix it, or dismiss it there with a reason.

Known false alarm: "Hard-coded cryptographic value" in `crates/importer/src/legacy_crypto.rs`. It is the public default password of mRemoteNG, needed to read its files. Dismiss it once as "False positive".

## Running them yourself

```bash
cargo install cargo-audit --locked && cargo audit
npm audit && npm --prefix ui audit
gitleaks git --redact .        # https://github.com/gitleaks/gitleaks
```

The versions of cargo-audit and gitleaks are fixed in security.yml together with their SHA-256; change both at once.
