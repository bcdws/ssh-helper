// Light or dark: the system's, until the user picks the other one.
import { colorScheme, setColorScheme, Storage } from "nsh";

const PREFERENCE = "colorScheme";

/** Before the first window shows, so that it does not open in the wrong one. */
export async function restoreScheme() {
  const chosen = await Storage.getItem(PREFERENCE).catch(() => null);
  if (chosen === "light" || chosen === "dark") setColorScheme(chosen);
}

export const isDark = () => colorScheme() === "dark";

/** Shows the other one. Back at the system's, it follows the system again. */
export async function switchScheme() {
  const next = isDark() ? "light" : "dark";
  setColorScheme("system");
  if (colorScheme() === next) return Storage.removeItem(PREFERENCE);
  setColorScheme(next);
  await Storage.setItem(PREFERENCE, next);
}
