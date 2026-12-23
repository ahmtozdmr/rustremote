/**
 * Runs the calls of one session one after another. Every command runs on its own
 * task in the backend, so two keys pressed quickly could overtake each other.
 */
export function inOrder<T, R = void>(send: (sessionId: string, data: T) => Promise<R>): (sessionId: string, data: T) => Promise<R> {
  const last = new Map<string, Promise<R>>();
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
