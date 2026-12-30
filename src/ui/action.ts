import { signal } from "nsh";
import { reason } from "../core/store";
import { notify } from "./Toast";

/** Runs one request at a time: `busy` while it runs, and a notice when it fails. */
export function action<A extends unknown[]>(run: (...args: A) => Promise<unknown>) {
  const busy = signal(false);
  const start = async (...args: A) => {
    if (busy()) return;
    busy.set(true);
    try {
      await run(...args);
    } catch (error) {
      notify("error", reason(error));
    } finally {
      busy.set(false);
    }
  };
  return { busy: () => busy(), start };
}
