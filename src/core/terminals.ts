// The terminals the user has open. Each is a window of its own.
import { signal } from "nsh";
import type { Host } from "./types";

export interface Terminal {
  id: number;
  /** The host's id. */
  host: string;
  alias: string;
  place: string;
}

/** As many as the core allows. */
const MOST = 5;

const open = signal<Terminal[]>([]);
let last = 0;

export const terminals = () => open();

/** A new number for the core: each connection of a terminal has its own. */
export const nextTerm = () => ++last;

export function openTerminal({ id, alias, user, host, port }: Host) {
  if (open().length >= MOST) throw new Error(`最多同时打开 ${MOST} 个终端，请先关掉一个`);
  open.update((all) => [...all, { id: nextTerm(), host: id, alias, place: `${user}@${host}:${port}` }]);
}

export const closeTerminal = (id: number) => open.update((all) => all.filter((one) => one.id !== id));
export const closeTerminals = () => open.set([]);
