// New versions, from the project's GitHub releases. NSH checks the manifest's signature against the
// key in nsh.json, and the download against the manifest.
import { signal, Storage } from "nsh";
import * as nsh from "nsh/updater";
import { reason, restart, stop } from "./store";

const DAY = 24 * 60 * 60 * 1000;
const PREFERENCE = "checkUpdates";

/** Tests put their own here: a headless run has no installed app to replace. */
export const updater: {
  /** Null in a development run. */
  version(): string | null;
  check(): Promise<nsh.AppUpdate | null>;
  download(onProgress: (part: number) => void, signal: AbortSignal): Promise<void>;
  install(): Promise<void>;
} = {
  version: () => nsh.shellInfo().version ?? null,
  check: () => nsh.checkForUpdate(),
  download: (onProgress, signal) => nsh.downloadUpdate(({ received, total }) => onProgress(total ? received / total : 0), { signal }),
  install: () => nsh.installAndRestart(),
};

const found = signal<nsh.AppUpdate | null>(null);
const automatic = signal(true);
const replacing = signal(false);

/** The newer version, once a check found one. */
export const update = () => found();
/** Whether the app looks for one by itself. */
export const checksItself = () => automatic();
/** The core is stopped, and the app is about to be replaced. */
export const installing = () => replacing();
/** Its dialog is open. */
export const updateShown = signal(false);

export async function check(): Promise<nsh.AppUpdate | null> {
  // Its dialog is at work with the one it shows.
  if (updateShown()) return found();
  found.set(await updater.check());
  return found();
}

function quietly() {
  if (automatic()) check().catch((error) => console.warn(`update check: ${reason(error)}`));
}

export async function setChecksItself(on: boolean) {
  automatic.set(on);
  await Storage.setItem(PREFERENCE, on ? "on" : "off");
  if (on) quietly();
}

/** Now, and once a day while the app stays in the tray. */
export async function startChecking() {
  automatic.set((await Storage.getItem(PREFERENCE)) !== "off");
  quietly();
  setInterval(quietly, DAY);
}

/** Ends only when it fails; the app is as it was then, with the vault locked. */
export async function install() {
  replacing.set(true);
  try {
    // Windows does not replace a program that runs.
    await stop();
    await updater.install();
  } catch (error) {
    replacing.set(false);
    restart();
    throw error;
  }
}
