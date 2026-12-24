// Route trace: the list that the answers of the hops add up to.
// Plain logic, also run by `npm --prefix ui test`.
import type { TraceNews } from "./api";

/** Questions to every hop. */
export const TRIES = 3;

export interface TraceHop {
  hop: number;
  /** Who answered; more than one when the packets take different ways. */
  from: string[];
  /** One per question: time in ms, null = no answer, undefined = still open. */
  times: (number | null | undefined)[];
}

export interface Trace {
  /** Address that is traced; null until the name is looked up. */
  address: string | null;
  host: string | null;
  /** By distance, from hop 1; a hop without news yet has open questions only. */
  hops: TraceHop[];
  /** Distance where the way ends, once somebody said so. */
  last: number | null;
  names: Readonly<Record<string, string>>;
  state: "running" | "stopped" | "reached" | "blocked" | "lost" | "no_name" | "only_ipv6" | "cannot_ping";
}

export const newTrace: Trace = { address: null, host: null, hops: [], last: null, names: {}, state: "running" };

const openHop = (hop: number): TraceHop => ({ hop, from: [], times: Array.from({ length: TRIES }, () => undefined) });

export function addNews(trace: Trace, news: TraceNews): Trace {
  switch (news.kind) {
    case "address":
      return { ...trace, host: news.host, address: news.address };
    case "name":
      return { ...trace, names: { ...trace.names, [news.address]: news.name } };
    case "end":
      return { ...trace, state: news.how };
    case "failed":
      return { ...trace, state: news.why };
    case "answer": {
      // Several distances are asked at once: the host itself also answers the questions that go beyond it.
      const last = news.last ? Math.min(news.hop, trace.last ?? news.hop) : trace.last;
      const count = Math.max(news.hop, trace.hops.length);
      const hops = Array.from({ length: count }, (_, i) => trace.hops[i] ?? openHop(i + 1)).map((hop) =>
        hop.hop !== news.hop
          ? hop
          : {
              ...hop,
              from: news.from === null || hop.from.includes(news.from) ? hop.from : [...hop.from, news.from],
              times: hop.times.map((time, i) => (i === news.question ? news.ms : time)),
            },
      );
      return { ...trace, last, hops: last === null ? hops : hops.slice(0, last) };
    }
  }
}

/** Hops up to the last one that answered, and the silent ones behind it as one range. */
export function shownHops({ hops, last }: Trace): { shown: TraceHop[]; silent: { from: number; to: number } | null } {
  const answered = last ?? hops.reduce((most, hop) => (hop.from.length > 0 ? hop.hop : most), 0);
  return { shown: hops.slice(0, answered), silent: answered < hops.length ? { from: answered + 1, to: hops.length } : null };
}

/** No answer to any question that is not open any more. */
export const isSilent = (hop: TraceHop): boolean => hop.from.length === 0 && hop.times.every((time) => time === null);

export const timeText = (ms: number): string => (ms < 1 ? "<1 ms" : `${Math.round(ms)} ms`);

type Translate = (key: string, vars?: Record<string, string | number>) => string;

/** How the trace ended, or that it still runs. */
export function resultText(trace: Trace, t: Translate): string {
  const { state, address, last } = trace;
  if (state === "running") return t(address === null ? "trace.looking_up" : "trace.running");
  if (state === "stopped") return t("trace.stopped");
  if (state === "reached") return t("trace.reached", { n: last ?? trace.hops.length });
  const end = shownHops(trace).shown.at(-1);
  if (state === "blocked") return end && end.from.length > 0 ? t("trace.blocked", { address: end.from.at(-1)! }) : t("trace.blocked_self");
  if (state === "lost") return end ? t("trace.lost", { n: end.hop, address: end.from.join(", ") }) : t("trace.lost_all");
  return t(`trace.failed_${state}`);
}

/** The list as text for a ticket or a mail, in the order of `tracert`. */
export function traceText(trace: Trace, name: string, nameOf: (address: string) => string, at: string, t: Translate): string {
  const { shown, silent } = shownHops(trace);
  const target = trace.address === null || trace.address === name ? name : `${name} (${trace.address})`;
  const cell = (time: number | null | undefined) => (time == null ? "*" : timeText(time)).padStart(8);
  const rows = shown.map((hop) => {
    const who = hop.from.map((address) => [address, nameOf(address)].filter(Boolean).join("  ")).join(", ");
    return `${String(hop.hop).padStart(3)}${hop.times.map(cell).join("")}  ${who || t("trace.silent")}`;
  });
  if (silent) rows.push(`${silent.from === silent.to ? silent.from : `${silent.from}-${silent.to}`}: ${t("trace.silent")}`.padStart(3));
  return [`${t("trace.title")}: ${target}, ${at}`, "", ...rows, ...(rows.length > 0 ? [""] : []), resultText(trace, t)].join("\n");
}
