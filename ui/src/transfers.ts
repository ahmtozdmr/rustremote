// File transfers that are running right now, by tab. Plain logic, also run by `npm --prefix ui test`.

export type TransferKind = "sftp" | "rdp" | "smb";

interface Running {
  /** The tabs whose connection it needs. */
  owners: string[];
  kind: TransferKind;
  stop: AbortController;
  /** False while it only waits, for a person or a connection. */
  busy: () => boolean;
  /** Settles when the transfer has ended and cleaned up; never rejects. */
  ended: Promise<unknown>;
}

export function createTransfers() {
  const running = new Set<Running>();
  const matching = (owners: string[], kind?: TransferKind) =>
    [...running].filter((item) => item.owners.some((owner) => owners.includes(owner)) && (kind === undefined || item.kind === kind));

  return {
    /** Run `work` as a transfer of tab `owner`, or of both tabs of a copy between servers. `work` ends itself when the signal is aborted. */
    async run<T>(owner: string | string[], kind: TransferKind, stop: AbortController, work: (signal: AbortSignal) => Promise<T>, busy: () => boolean = () => true): Promise<T> {
      const result = work(stop.signal);
      const item: Running = { owners: [owner].flat(), kind, stop, busy, ended: result.catch(() => undefined) };
      running.add(item);
      try {
        return await result;
      } finally {
        running.delete(item);
      }
    },

    /** Whether a transfer is at work in any tab. */
    any: (): boolean => [...running].some((item) => item.busy()),

    /** Kinds of transfer in these tabs that have not ended, waiting ones too. */
    kinds(owners: string[]): TransferKind[] {
      return [...new Set(matching(owners).map((item) => item.kind))];
    },

    /** Stop the transfers of these tabs and wait until they have cleaned up, at most `waitMs`. */
    async cancel(owners: string[], waitMs: number, kind?: TransferKind): Promise<void> {
      const items = matching(owners, kind);
      if (items.length === 0) return;
      for (const item of items) item.stop.abort();
      let timer: ReturnType<typeof setTimeout> | undefined;
      const timeout = new Promise<void>((resolve) => {
        timer = setTimeout(resolve, waitMs);
      });
      await Promise.race([Promise.all(items.map((item) => item.ended)), timeout]);
      clearTimeout(timer);
    },
  };
}

/** The app's transfers. */
export const transfers = createTransfers();
