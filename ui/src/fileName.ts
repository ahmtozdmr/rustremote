// Names for new remote files. Plain logic, also run by `npm --prefix ui test`.

/** Same rule as `validate_file_name` in Rust, which sees only the finished path. */
export function isFileName(name: string): boolean {
  return name.trim() !== "" && name !== "." && name !== ".." && !/[\\/\0]/.test(name);
}

/** `file.ext` with the name of a folder in front, without characters Windows refuses in file names. */
export function exportName(file: string, folder: string | null): string {
  const clean = (folder ?? "").replace(/[<>:"/\\|?*\u0000-\u001f]/g, "-").trim();
  return clean ? `${clean}-${file}` : file;
}
