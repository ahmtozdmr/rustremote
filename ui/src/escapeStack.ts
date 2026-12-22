// Which open layer Esc closes. Plain logic, also run by `npm --prefix ui test`.

/** Priority of the layers, highest first. */
export const ESC = { menu: 40, dialog: 30, search: 20, tree: 10 } as const;

/** Returns false when there was nothing to do, so that a lower layer gets the key. */
type Handler = () => boolean | void;

export function createEscapeStack() {
  const layers: { level: number; handler: Handler }[] = [];
  return {
    /** Register a layer; the result removes it. */
    push(level: number, handler: Handler): () => void {
      const layer = { level, handler };
      layers.push(layer);
      return () => {
        const at = layers.indexOf(layer);
        if (at >= 0) layers.splice(at, 1);
      };
    },
    /** Close exactly one layer: the highest level, the newest within it. */
    run(): boolean {
      const order = layers.map((layer, at) => ({ layer, at })).sort((a, b) => b.layer.level - a.layer.level || b.at - a.at);
      return order.some(({ layer }) => layer.handler() !== false);
    },
  };
}
