import { useEffect, useState } from "react";
import { findMaker, macNote } from "./address";
import { t } from "./i18n";

let list: Promise<string> | null = null;
/** The list of the IEEE, 1 MB: read when the first MAC address is looked at. */
const makers = () => (list ??= import("./data/oui.txt?raw").then((m) => m.default));

/** Maker of a MAC address or why it has none; empty while the list is being read. */
export function useMaker(mac: string | null): string {
  const [found, setFound] = useState<{ mac: string; text: string } | null>(null);
  useEffect(() => {
    if (!mac) return;
    let current = true;
    makers()
      .then((text) => {
        const note = macNote(mac);
        if (current) setFound({ mac, text: findMaker(text, mac) ?? t(note ? `mac.${note}` : "mac.unknown") });
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [mac]);
  return found && found.mac === mac ? found.text : "";
}
