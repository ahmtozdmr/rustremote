import type { IBuffer, IBufferCell, IMarker } from "@xterm/xterm";

/**
 * A marker that stays on its row. xterm's own markers are disposed when a part of
 * the screen is cleared and get line -1 before their decoration is looked up in a
 * list sorted by line: it is not found, stays in the list and breaks its order.
 * The rows are worked out again after every write, so nothing has to move here.
 */
export function fixedMarker(line: number): IMarker {
  const nothing = { dispose: () => undefined };
  return { id: -1, isDisposed: false, line, onDispose: () => nothing, ...nothing };
}

/** For every UTF-16 unit of the joined text of the rows, the cell it is drawn in. */
export function cellIndexes(buffer: IBuffer, top: number, end: number, cell: IBufferCell): number[] {
  const indexes: number[] = [];
  let index = 0;
  for (let row = top; row < end; row++) {
    const line = buffer.getLine(row);
    if (!line) continue;
    for (let x = 0; x < line.length; x++, index++) {
      const c = line.getCell(x, cell);
      if (!c || c.getWidth() === 0) continue;
      for (let i = 0; i < Math.max(1, c.getChars().length); i++) indexes.push(index);
    }
  }
  return indexes;
}
