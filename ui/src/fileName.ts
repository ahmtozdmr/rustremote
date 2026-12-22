// Names for new remote files. Plain logic, also run by `npm --prefix ui test`.

/** Same rule as `validate_file_name` in Rust, which sees only the finished path. */
export function isFileName(name: string): boolean {
  return name.trim() !== "" && name !== "." && name !== ".." && !/[\\/\0]/.test(name);
}
