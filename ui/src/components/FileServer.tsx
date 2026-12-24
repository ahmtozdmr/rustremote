import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, formatBytes, type SharedFolder } from "../api";
import { t, useLang } from "../i18n";
import { durationText } from "../monitor";
import { deviceCommands, isAwkward, MINUTES, type Refusal, type Transfer } from "../tftp";
import { clearFileServer, closeFileServer, openFileServer, useFileServer, type FileServer as Running } from "../tftpStore";
import { danger, Frame, plain, primary, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import { input } from "./settingsForm";

/** No request within this time: probably the Windows firewall. */
const QUIET_MS = 20_000;

/** Folder and device of the last time, until the program ends. */
let remembered = { folder: "", device: "", minutes: 30 };

/** Give one device files from one folder over TFTP, for a limited time. */
export default function FileServer({ device, onClose }: { device: string | null; onClose: () => void }) {
  useLang();
  const server = useFileServer();
  /** Device for the next server; null = show the one that is there. */
  const [again, setAgain] = useState(() => (server?.state === "closed" ? device : null));
  if (server && again === null) return <Open server={server} onClose={onClose} onAgain={setAgain} />;
  return <Setup device={again || device || remembered.device} onClose={onClose} onStarted={() => setAgain(null)} />;
}

function Setup({ device: startDevice, onClose, onStarted }: { device: string; onClose: () => void; onStarted: () => void }) {
  const [folder, setFolder] = useState(remembered.folder);
  const [device, setDevice] = useState(startDevice);
  const [minutes, setMinutes] = useState(remembered.minutes);
  const [shared, setShared] = useState<SharedFolder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!folder) return;
    let gone = false;
    setShared(null);
    setError(null);
    api
      .tftpFolder(folder)
      .then((found) => !gone && setShared(found))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [folder]);

  async function choose() {
    const path = await open({ directory: true, title: t("tftp.folder") });
    if (typeof path === "string") setFolder(path);
  }
  async function start() {
    setBusy(true);
    setError(null);
    try {
      await openFileServer(folder, device.trim(), minutes);
      remembered = { folder, device: device.trim(), minutes };
      onStarted();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Frame
      title={t("tftp.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className={quiet} onClick={onClose}>{t("common.cancel_btn")}</button>
          <button type="button" data-tftp-start className={primary} disabled={busy || !shared || shared.count === 0 || !device.trim()} onClick={() => void start()}>
            {t("tftp.start", { duration: durationText(minutes * 60_000, t) })}
          </button>
        </>
      }
    >
      <p className="text-slate-400">{t("tftp.intro")}</p>
      <div className="grid grid-cols-[9rem_1fr] items-start gap-x-4 gap-y-3">
        <span className="pt-1.5">{t("tftp.folder")}</span>
        <div className="flex gap-2">
          <input className={`${input} font-mono`} aria-label={t("tftp.folder")} readOnly value={folder} placeholder={t("tftp.no_folder")} />
          <button type="button" className={`${plain} shrink-0`} onClick={() => void choose()}>{t("tools.browse")}</button>
        </div>
        <label htmlFor="tftp-device" className="pt-1.5">{t("tftp.device")}</label>
        <div>
          <input id="tftp-device" className={`${input} font-mono`} value={device} spellCheck={false} placeholder="10.20.4.17" onChange={(e) => setDevice(e.target.value)} />
          <p className="mt-1 text-xs text-slate-500">{t("tftp.device_hint")}</p>
        </div>
        <label htmlFor="tftp-minutes" className="pt-1.5">{t("tftp.minutes")}</label>
        <select id="tftp-minutes" className={input} style={{ width: "12rem" }} value={minutes} onChange={(e) => setMinutes(Number(e.target.value))}>
          {MINUTES.map((n) => (
            <option key={n} value={n}>{durationText(n * 60_000, t)}</option>
          ))}
        </select>
      </div>
      {error && <p role="alert" className="select-text whitespace-pre-line text-red-400">{error}</p>}
      <div className="flex min-h-0 flex-1 flex-col">
        {shared && (
          <>
            <p className={`mb-1 text-xs ${shared.count === 0 ? "text-amber-400" : "text-slate-400"}`}>{shared.count === 0 ? t("tftp.folder_empty") : t("tftp.shared", { n: shared.count })}</p>
            {shared.count > 0 && (
              <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 py-1 text-xs" data-tftp-files>
                {shared.files.map((file) => (
                  <li key={file.name} className="flex gap-3 px-3 py-0.5">
                    <span className="min-w-0 flex-1 truncate font-mono">{file.name}</span>
                    <span className="shrink-0 tabular-nums text-slate-500">{formatBytes(file.size)}</span>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </div>
      <p className="rounded-md bg-amber-900 px-3 py-2 text-xs leading-relaxed text-amber-200">{t("tftp.warning")}</p>
    </Frame>
  );
}

function transferText({ end, size, sent }: Transfer): string {
  if (!end) return `${size > 0 ? Math.floor((100 * sent) / size) : 0}%`;
  if (end.ok) return t("tftp.done", { duration: durationText(end.ms, t) });
  if (end.reason === "refused") return t("tftp.failed_refused", { text: end.detail || "?" });
  if (end.reason === "io") return t("tftp.failed_io", { text: end.detail ?? "" });
  return t(end.reason === "stopped" ? "tftp.failed_stopped" : "tftp.failed_no_answer");
}

function TransferRow({ transfer }: { transfer: Transfer }) {
  const { end, size, sent } = transfer;
  const color = !end ? "text-sky-300" : end.ok ? "text-emerald-400" : "text-red-400";
  return (
    <li className="px-3 py-1" data-tftp-transfer={end ? (end.ok ? "done" : end.reason) : "running"}>
      <div className="flex gap-3">
        <span className="min-w-0 flex-1 truncate font-mono">{transfer.file}</span>
        <span className="shrink-0 tabular-nums text-slate-500">{end ? formatBytes(size) : `${formatBytes(sent)} / ${formatBytes(size)}`}</span>
      </div>
      <p className={`select-text ${color}`}>{transferText(transfer)}</p>
      {!end && (
        <div className="mt-1 h-1 overflow-hidden rounded bg-slate-800">
          <div className="h-full bg-sky-500" style={{ width: `${size > 0 ? (100 * sent) / size : 0}%` }} />
        </div>
      )}
    </li>
  );
}

function RefusalRow({ refusal, onUse }: { refusal: Refusal; onUse: (address: string) => void }) {
  return (
    <li className="flex items-center gap-3 px-3 py-1 text-amber-400" data-tftp-refusal={refusal.kind}>
      <span className="min-w-0 flex-1 select-text">
        {t(`tftp.${refusal.kind}`, { what: refusal.what })}
        {refusal.n > 1 && ` (${refusal.n}×)`}
      </span>
      {refusal.kind === "stranger" && (
        <button type="button" className="shrink-0 rounded border border-slate-700 px-2 text-slate-300 hover:bg-slate-800" onClick={() => onUse(refusal.what)}>
          {t("tftp.use_address")}
        </button>
      )}
    </li>
  );
}

function Open({ server, onClose, onAgain }: { server: Running; onClose: () => void; onAgain: (device: string) => void }) {
  const [now, setNow] = useState(Date.now);
  const [openedAt] = useState(Date.now);
  const [shared, setShared] = useState<SharedFolder | null>(null);
  const [chosen, setChosen] = useState("");
  const closed = server.state === "closed";
  useEffect(() => {
    if (closed) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [closed]);
  useEffect(() => {
    void api.tftpFolder(server.folder).then(setShared).catch(() => setShared(null));
  }, [server.folder]);

  // Firmware is usually the largest file there.
  const largest = shared?.files.reduce((a, b) => (b.size > a.size ? b : a), shared.files[0]!)?.name;
  const file = chosen || server.transfers[0]?.file || largest || "";
  const quietSoFar = server.transfers.length === 0 && server.refusals.length === 0;
  const running = server.transfers.some((transfer) => !transfer.end);
  const setUp = (device: string) => {
    closeFileServer(false);
    onAgain(device);
  };

  return (
    <Frame
      title={t("tftp.title")}
      onClose={onClose}
      side={
        <span className={`rounded-full px-2 py-0.5 text-xs font-semibold tabular-nums ${closed ? "bg-slate-800 text-slate-300" : "bg-amber-900 text-amber-200"}`} data-tftp-state={server.state}>
          {server.state === "open" ? t("tftp.open_for", { duration: durationText(server.endsAt - now, t) }) : t(closed ? "tftp.closed" : "tftp.closing")}
        </span>
      }
      footer={
        <>
          <p className="mr-auto text-xs text-slate-500">{!closed && t("tftp.goes_on")}</p>
          {closed ? (
            <button type="button" className={plain} onClick={() => { clearFileServer(); onAgain(server.device); }}>{t("tftp.again")}</button>
          ) : (
            <>
              {running && server.state === "open" && <button type="button" className={plain} onClick={() => closeFileServer(false)}>{t("tftp.stop_after")}</button>}
              <button type="button" data-tftp-stop className={danger} onClick={() => closeFileServer(true)}>{t("tftp.stop")}</button>
            </>
          )}
          <button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      <dl className="grid grid-cols-[9rem_1fr] gap-x-4 gap-y-1">
        <dt className="text-slate-400">{t("tftp.address")}</dt>
        <dd className="flex items-center gap-2"><span className="select-text font-mono text-base font-semibold" data-tftp-address>{server.address}</span><CopyButton text={server.address} /></dd>
        <dt className="text-slate-400">{t("tftp.only_for")}</dt>
        <dd className="select-text font-mono">{server.device}</dd>
        <dt className="text-slate-400">{t("tftp.folder")}</dt>
        <dd className="truncate font-mono" title={server.folder}>{server.folder}</dd>
      </dl>
      {!closed && file && (
        <section className="space-y-1.5">
          <div className="flex items-center gap-3 text-xs text-slate-400">
            <span className="shrink-0">{t("tftp.type_on_device")}</span>
            <select className="min-w-0 rounded-md border border-slate-700 bg-slate-950 px-2 py-0.5 font-mono outline-none" aria-label={t("tftp.file")} value={file} onChange={(e) => setChosen(e.target.value)}>
              {!shared?.files.some((f) => f.name === file) && <option value={file}>{file}</option>}
              {shared?.files.map((f) => <option key={f.name} value={f.name}>{f.name}</option>)}
            </select>
          </div>
          <ul className="space-y-0.5 text-xs">
            {deviceCommands(server.address, file).map(({ title, command }) => (
              <li key={title} className="flex items-center gap-3">
                <span className="w-20 shrink-0 text-slate-400">{title}</span>
                <code className="min-w-0 select-text truncate rounded bg-slate-950 px-2 py-0.5" title={command}>{command}</code>
                <CopyButton text={command} />
              </li>
            ))}
          </ul>
          <p className={`text-xs ${isAwkward(file) ? "text-amber-400" : "text-slate-500"}`}>{t(isAwkward(file) ? "tftp.awkward_name" : "tftp.commands_hint")}</p>
        </section>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 py-1 text-xs" data-tftp-log>
        {quietSoFar && (
          <p className="px-3 py-1 text-slate-500">
            {t(closed ? "tftp.nothing_came" : "tftp.waiting")}
            {!closed && now - openedAt > QUIET_MS && <span className="mt-1 block text-amber-400">{t("tftp.firewall_hint")}</span>}
          </p>
        )}
        <ul>
          {server.transfers.map((transfer) => <TransferRow key={transfer.id} transfer={transfer} />)}
          {server.refusals.map((refusal) => <RefusalRow key={`${refusal.kind} ${refusal.what}`} refusal={refusal} onUse={setUp} />)}
        </ul>
      </div>
    </Frame>
  );
}
