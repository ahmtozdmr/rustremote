/**
 * Runs the calls of one session one after another. Every command runs on its own
 * task in the backend, so two keys pressed quickly could overtake each other.
 */
export function inOrder<T>(send: (sessionId: string, data: T) => Promise<void>): (sessionId: string, data: T) => Promise<void> {
  const last = new Map<string, Promise<void>>();
  return (sessionId, data) => {
    const run = () => send(sessionId, data);
    const previous = last.get(sessionId);
    // A failed call must not hold back the next one.
    const current = previous ? previous.then(run, run) : run();
    last.set(sessionId, current);
    const forget = () => {
      if (last.get(sessionId) === current) last.delete(sessionId);
    };
    current.then(forget, forget);
    return current;
  };
}
