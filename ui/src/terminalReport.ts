/**
 * What xterm sends by itself: answers to a server that asks for the cursor, the
 * terminal type, a mode, the size or a colour, and that the terminal got or lost
 * the focus. No key.
 */
const REPORT = /^\x1b(?:\[[?>]?[\d;]*(?:[cRnt]|\$y)|\[[IO]|[P\]][^\x1b]*\x1b\\)$/;

export const isReport = (data: string): boolean => REPORT.test(data);
