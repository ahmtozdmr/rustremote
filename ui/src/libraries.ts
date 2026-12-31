/**
 * Direct dependencies shown in Settings > About. Versions are the locked ones
 * (Cargo.lock, ui/package-lock.json) and licenses come from each package's own
 * manifest. `npm --prefix ui run check` fails when a version here is stale.
 */
export interface Library {
  name: string;
  version: string;
  license: string;
}

const DUAL = "MIT OR Apache-2.0";

export const LIBRARIES: { titleKey: string; lock: "cargo" | "npm"; items: Library[] }[] = [
  {
    titleKey: "about.lib_app",
    lock: "cargo",
    items: [
      { name: "tauri", version: "2.13.1", license: DUAL },
      { name: "tauri-plugin-dialog", version: "2.9.0", license: DUAL },
      { name: "tokio", version: "1.54.2", license: "MIT" },
      { name: "serde", version: "1.0.230", license: DUAL },
      { name: "serde_json", version: "1.0.157", license: DUAL },
      { name: "thiserror", version: "2.0.21", license: DUAL },
      { name: "tracing", version: "0.1.45", license: "MIT" },
      { name: "tracing-subscriber", version: "0.3.24", license: "MIT" },
      { name: "uuid", version: "1.29.3", license: DUAL },
      { name: "jiff", version: "1.1.1", license: "Unlicense OR MIT" },
      { name: "arboard", version: "3.7.0", license: DUAL },
      { name: "reqwest", version: "0.13.5", license: DUAL },
      { name: "rustls", version: "0.23.49", license: "Apache-2.0 OR ISC OR MIT" },
    ],
  },
  {
    titleKey: "about.lib_protocols",
    lock: "cargo",
    items: [
      { name: "russh", version: "0.67.1", license: "Apache-2.0" },
      { name: "russh-sftp", version: "4.0.0", license: "Apache-2.0" },
      { name: "ironrdp", version: "0.19.0", license: DUAL },
      { name: "ironrdp-tokio", version: "0.14.0", license: DUAL },
      { name: "ironrdp-tls", version: "0.3.2", license: DUAL },
      { name: "ironrdp-rdpsnd-native", version: "0.10.0", license: DUAL },
      { name: "vnc-rs", version: "0.6.1", license: DUAL },
      { name: "serialport", version: "4.10.1", license: "MPL-2.0" },
      { name: "windows", version: "0.62.2", license: DUAL },
    ],
  },
  {
    titleKey: "about.lib_vault",
    lock: "cargo",
    items: [
      { name: "rusqlite", version: "0.44.0", license: "MIT" },
      { name: "flate2", version: "1.1.11", license: DUAL },
      { name: "similar", version: "3.3.0", license: "Apache-2.0" },
      { name: "argon2", version: "0.5.3", license: DUAL },
      { name: "aes-gcm", version: "0.10.3", license: DUAL },
      { name: "ed25519-dalek", version: "3.0.0", license: "BSD-3-Clause" },
      { name: "flate2", version: "1.1.11", license: DUAL },
      { name: "zeroize", version: "1.9.2", license: DUAL },
      { name: "keyring", version: "3.6.3", license: DUAL },
      { name: "memsafe", version: "1.1.0", license: "MIT" },
      { name: "calamine", version: "0.40.0", license: "MIT" },
      { name: "roxmltree", version: "0.21.3", license: DUAL },
      { name: "base64", version: "0.22.1", license: DUAL },
      { name: "aes", version: "0.8.4", license: DUAL },
      { name: "cbc", version: "0.1.2", license: DUAL },
      { name: "pbkdf2", version: "0.12.2", license: DUAL },
      { name: "sha1", version: "0.10.7", license: DUAL },
      { name: "md-5", version: "0.10.6", license: DUAL },
    ],
  },
  {
    titleKey: "about.lib_ui",
    lock: "npm",
    items: [
      { name: "react", version: "19.3.1", license: "MIT" },
      { name: "react-dom", version: "19.3.1", license: "MIT" },
      { name: "@xterm/xterm", version: "6.0.0", license: "MIT" },
      { name: "@xterm/addon-fit", version: "0.11.0", license: "MIT" },
      { name: "@xterm/addon-serialize", version: "0.14.0", license: "MIT" },
      { name: "@xterm/addon-web-links", version: "0.12.0", license: "MIT" },
      { name: "@xterm/addon-webgl", version: "0.19.0", license: "MIT" },
      { name: "@codemirror/state", version: "6.7.6", license: "MIT" },
      { name: "@codemirror/view", version: "6.44.4", license: "MIT" },
      { name: "@codemirror/commands", version: "6.11.2", license: "MIT" },
      { name: "@codemirror/search", version: "6.7.3", license: "MIT" },
      { name: "@tauri-apps/api", version: "2.13.0", license: DUAL },
      { name: "@tauri-apps/plugin-dialog", version: "2.9.0", license: DUAL },
      { name: "tailwindcss", version: "4.3.5", license: "MIT" },
      { name: "vite", version: "8.4.4", license: "MIT" },
      { name: "typescript", version: "7.1.2", license: "Apache-2.0" },
    ],
  },
];
