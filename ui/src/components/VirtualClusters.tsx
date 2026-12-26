import { useState } from "react";
import { api, type VirtualInventory } from "../api";
import { t } from "../i18n";
import VirtualServer from "./VirtualServer";

interface Props {
  inventory: VirtualInventory;
  /** A cluster was read itself. */
  onRead: (inventory: VirtualInventory) => void;
}

/** The clusters of a Datacenter Manager. It does not know every address, so a cluster can be given a login of its own. */
export default function VirtualClusters({ inventory, onRead }: Props) {
  const [open, setOpen] = useState<string | null>(null);
  const { clusters } = inventory;
  const rest = clusters.filter((cluster) => cluster.problem);
  return (
    <div className="shrink-0 space-y-1.5 rounded-md border border-slate-800 p-3 text-xs">
      <p className="text-slate-300">{t("virtual.clusters", { n: clusters.length, read: clusters.length - rest.length })}</p>
      {rest.length > 0 && (
        <>
          {!open && <p className="text-slate-500">{t("virtual.clusters_hint")}</p>}
          <ul className="max-h-[36vh] space-y-1 overflow-y-auto">
            {/* The form needs the room of the others. */}
            {rest.filter((cluster) => !open || cluster.name === open).map((cluster) => (
              <li key={cluster.name} data-cluster={cluster.name}>
                <div className="flex items-center gap-2">
                  <span className="max-w-48 truncate font-medium" title={cluster.name}>
                    {cluster.name}
                  </span>
                  <span className={`min-w-0 flex-1 ${cluster.problem === "no_login" ? "text-slate-400" : "text-amber-400"}`}>
                    {cluster.problem && t(`virtual.cluster.${cluster.problem}`)}
                    {cluster.unknown > 0 && ` ${t("virtual.cluster_unknown", { n: cluster.unknown })}`}
                  </span>
                  {open !== cluster.name && (
                    <button type="button" className="shrink-0 rounded-md border border-slate-700 px-2 py-0.5 hover:bg-slate-800" onClick={() => setOpen(cluster.name)}>
                      {t("virtual.cluster_login")}
                    </button>
                  )}
                </div>
                {open === cluster.name && (
                  <div className="mt-1.5 rounded-md border border-slate-700 p-3">
                    <VirtualServer
                      source="proxmox"
                      cluster
                      address={cluster.address}
                      fetch={(request, onProgress, signal) => api.virtualCluster(inventory.id, cluster.name, request, onProgress, signal)}
                      onRead={(next) => {
                        setOpen(null);
                        onRead(next);
                      }}
                      onClose={() => setOpen(null)}
                    />
                  </div>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}
