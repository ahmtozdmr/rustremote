import { useEffect, useState } from "react";
import { api } from "./api";

let nativeRdp: Promise<boolean> | null = null;

/** Whether this build can show RDP with the Windows RDP control (Windows only). */
export function hasNativeRdp(): Promise<boolean> {
  nativeRdp ??= api
    .appInfo()
    .then((info) => info.nativeRdp)
    .catch(() => false);
  return nativeRdp;
}

/** False until the app has answered, and on systems without the control. */
export function useNativeRdp(): boolean {
  const [available, setAvailable] = useState(false);
  useEffect(() => {
    let live = true;
    void hasNativeRdp().then((value) => live && setAvailable(value));
    return () => {
      live = false;
    };
  }, []);
  return available;
}
