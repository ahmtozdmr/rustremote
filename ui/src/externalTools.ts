// External tools: the user's own programs in the menu of a host.
// The rules for the variables are in Rust (`external_tool.rs`), which also starts the program.

/** Variables a tool can use; there is none for the password on purpose. */
export const TOOL_VARIABLES = ["host", "port", "user", "domain", "name"] as const;

export interface ToolSample {
  name: string;
  program: string;
  args: string;
  console: boolean;
}

/** Starting points for the form. A program without a path has to be on the PATH, or is chosen by the user. */
export const TOOL_SAMPLES: ToolSample[] = [
  { name: "Tracert", program: "tracert", args: "{{host}}", console: true },
  { name: "Ping", program: "ping", args: "-t {{host}}", console: true },
  { name: "WinBox", program: "winbox64.exe", args: "{{host}} {{user=admin}}", console: false },
  { name: "PuTTY", program: "putty.exe", args: "-ssh {{user}}@{{host}} -P {{port}}", console: false },
  { name: "WinSCP", program: "WinSCP.exe", args: "sftp://{{user}}@{{host}}:{{port}}/", console: false },
  { name: "Wireshark", program: "%ProgramFiles%\\Wireshark\\Wireshark.exe", args: '-k -f "host {{host}}"', console: false },
];

/** Put `text` in place of the selection; returns the new value and where the cursor goes. */
export function insertAt(value: string, start: number, end: number, text: string): { value: string; cursor: number } {
  return { value: value.slice(0, start) + text + value.slice(end), cursor: start + text.length };
}
