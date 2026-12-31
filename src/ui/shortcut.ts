import { keymap } from "nsh";

let dialogs = 0;

/** A dialog opened: shortcuts rest until the function given back is called. */
export function holdShortcuts() {
  dialogs++;
  return () => {
    dialogs--;
  };
}

/** Runs `run` on `keys` while the component calling this shows, and no dialog does. */
export function shortcut(keys: string, run: () => void) {
  keymap.bind(keys, () => {
    if (!dialogs) run();
  });
}

/** `keys` as this computer writes them. */
export const keyLabel = (keys: string) => keymap.label(keys);
