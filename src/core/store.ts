// The core's state, as signals, and calls to it.
import { computed, signal } from "nsh";
import type { Connect, Link } from "./link";
import type { CoreState, Methods, Notes, TerminalMessage } from "./types";

export class CoreError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

const state = signal<CoreState | null>(null);
const fault = signal<string | null>(null);

/** Null until the core answered for the first time. */
export const coreState = () => state();
/** Why there is no core, when it could not start or went away. */
export const coreFault = () => fault();
export const vault = () => state()?.vault ?? null;
export const hosts = () => state()?.hosts ?? [];
export const keys = () => state()?.keys ?? [];
export const approvals = () => state()?.approvals ?? [];
export const activity = () => state()?.activity ?? [];
export const settings = () => state()?.settings ?? null;
/** A PIN can be given in place of the master password. How long it is stays unsaid. */
export const pinWorks = () => !!state()?.pinDigits;
export const hasChip = () => state()?.chip ?? false;
export const pinSet = () => state()?.pinSet ?? false;
export const server = () => state()?.server ?? null;
/** Requests someone waits for. */
export const waiting = computed(() => approvals().filter((entry) => entry.waiting));

type Pending = { resolve(value: unknown): void; reject(error: CoreError): void };

let connect: Connect | null = null;
let link: Link | null = null;
let last = 0;
const pending = new Map<number, Pending>();
const listeners = new Map<number, (message: TerminalMessage) => void>();
let ended: (() => void) | null = null;

function gone(message: string) {
  link = null;
  state.set(null);
  fault.update((known) => known ?? message);
  for (const call of pending.values()) call.reject(new CoreError("gone", message));
  pending.clear();
  for (const [term, listener] of [...listeners]) listener({ term, end: { lost: true, code: null } });
  ended?.();
}

function receive(line: string) {
  const message = JSON.parse(line) as {
    event?: "state" | "fatal" | "terminal";
    data?: unknown;
    id?: number;
    result?: unknown;
    error?: { code: string; message: string };
  };
  if (message.event === "state") state.set(message.data as CoreState);
  else if (message.event === "terminal") {
    const said = message.data as TerminalMessage;
    listeners.get(said.term)?.(said);
  } else if (message.event === "fatal") fault.set((message.data as { message: string }).message);
  else if (message.id !== undefined) {
    const call = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) call?.reject(new CoreError(message.error.code, message.error.message));
    else call?.resolve(message.result);
  }
}

export function start(by: Connect) {
  connect = by;
  restart();
}

export function restart() {
  if (!connect || link) return;
  fault.set(null);
  try {
    link = connect({ line: receive, exit: () => gone("后台核心已退出") });
  } catch (error) {
    gone(`后台核心无法启动：${error instanceof Error ? error.message : String(error)}`);
  }
}

/** Ends the core, and waits until its program is free to be replaced. `restart` starts it again. */
export function stop(): Promise<void> {
  if (!link) return Promise.resolve();
  const done = new Promise<void>((resolve) => {
    ended = resolve;
  });
  link.close();
  return done.finally(() => {
    ended = null;
  });
}

export function call<M extends keyof Methods>(method: M, params: Methods[M][0]): Promise<Methods[M][1]> {
  return new Promise((resolve, reject) => {
    if (!link) return reject(new CoreError("gone", "后台核心没有运行"));
    const id = ++last;
    pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
    try {
      link.send(JSON.stringify({ id, method, params }));
    } catch {
      pending.delete(id);
      reject(new CoreError("gone", "后台核心没有响应"));
    }
  });
}

/** Hears what terminal `term` sends, until the function given back is called. */
export function listen(term: number, listener: (message: TerminalMessage) => void) {
  listeners.set(term, listener);
  return () => {
    listeners.delete(term);
  };
}

/** Tells the core something that has no answer. */
export function tell<M extends keyof Notes>(method: M, params: Notes[M]) {
  try {
    link?.send(JSON.stringify({ method, params }));
  } catch {
    // It is going away, and says so itself.
  }
}

/** What went wrong, for the user. */
export const reason = (error: unknown) => (error instanceof Error ? error.message : String(error));
export const codeOf = (error: unknown) => (error instanceof CoreError ? error.code : "");
