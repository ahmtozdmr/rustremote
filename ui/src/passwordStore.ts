// The password that was generated last. It stays while the panel or window is
// closed, so that it is not lost before it is written down, and is forgotten when
// the vault is locked or the app ends. Only the choices are stored, never a password.
import { useSyncExternalStore } from "react";
import { checkedOptions, generatePassword, type PasswordOptions } from "./password";

const KEY = "rustremote.password.options";

interface State {
  options: PasswordOptions;
  password: string;
}

function storedOptions(): PasswordOptions {
  try {
    return checkedOptions(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return checkedOptions(null);
  }
}

let state: State | null = null;
const listeners = new Set<() => void>();

function current(): State {
  if (!state) {
    const options = storedOptions();
    state = { options, password: generatePassword(options) };
  }
  return state;
}

function set(next: State | null) {
  state = next;
  for (const listener of listeners) listener();
}

export function usePassword(): State {
  return useSyncExternalStore((listener) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  }, current);
}

export function newPassword(change: Partial<PasswordOptions> = {}) {
  const options = checkedOptions({ ...current().options, ...change });
  localStorage.setItem(KEY, JSON.stringify(options));
  set({ options, password: generatePassword(options) });
}

export const forgetPassword = () => set(null);
