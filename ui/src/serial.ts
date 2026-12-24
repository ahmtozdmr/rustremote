// Serial (COM) hosts. Plain logic, also run by `npm --prefix ui test`.
import type { Protocol, SerialLine } from "./api";

/** What most consoles use, like `SerialLine::default()` in the backend. */
export const DEFAULT_LINE: SerialLine = { baud: 9600, data_bits: 8, parity: "none", stop_bits: 1, flow: "none" };

/** Speeds to choose from; 9600 for most switches, 115200 for newer ones and small computers. */
export const BAUDS = [300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];

/** The host is an address: it can be checked, pinged and opened in other programs. */
export function onNetwork(protocol: Protocol): boolean {
  return protocol !== "serial";
}

/** Short name on badges and in lists. "COM" is what the port is called on Windows. */
export function protocolTag(protocol: Protocol): string {
  return protocol === "serial" ? "COM" : protocol.toUpperCase();
}

/** "9600 8N1", as consoles are described in manuals. */
export function lineText(line: SerialLine): string {
  const flow = { none: "", software: " XON/XOFF", hardware: " RTS/CTS" }[line.flow];
  return `${line.baud} ${line.data_bits}${line.parity[0]!.toUpperCase()}${line.stop_bits}${flow}`;
}

/** "COM3" and "com3:" are ports, whatever protocol is chosen; `null` for anything else. */
export function comPort(text: string): string | null {
  const match = /^(com\d{1,3}):?$/i.exec(text.trim());
  return match ? match[1]!.toUpperCase() : null;
}
