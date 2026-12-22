// Share names Windows accepts; the same rule as `Share::parse` in crates/core/src/smb.rs.
// Plain logic, also run by `npm --prefix ui test`.

const FORBIDDEN = /[\\/"'[\]:|<>+=;,*?\p{Cc}]/u;

export function isShareName(text: string): boolean {
  const name = text.trim();
  return name !== "" && name !== "." && !name.includes("..") && [...name].length <= 80 && !FORBIDDEN.test(name);
}
