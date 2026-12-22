import { useEffect, useState } from "react";
import { api, type AppInfo } from "./api";

type Feature = "nativeRdp" | "smbShares";

let info: Promise<AppInfo | null> | null = null;

/** Whether this build has a feature that only exists on Windows. */
function hasFeature(feature: Feature): Promise<boolean> {
  info ??= api.appInfo().catch(() => null);
  return info.then((i) => i?.[feature] ?? false);
}

/** Whether this build can show RDP with the Windows RDP control (Windows only). */
export function hasNativeRdp(): Promise<boolean> {
  return hasFeature("nativeRdp");
}

/** False until the app has answered, and on systems without the feature. */
function useFeature(feature: Feature): boolean {
  const [available, setAvailable] = useState(false);
  useEffect(() => {
    let live = true;
    void hasFeature(feature).then((value) => live && setAvailable(value));
    return () => {
      live = false;
    };
  }, [feature]);
  return available;
}

export const useNativeRdp = () => useFeature("nativeRdp");

/** Whether shares of a host can be opened in File Explorer. */
export const useSmbShares = () => useFeature("smbShares");
