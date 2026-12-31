// Where the user is in the main window. Kept while it is closed to the tray.
import { signal } from "nsh";

export type PageName = "hosts" | "keys" | "activity" | "clients" | "settings";

export const page = signal<PageName>("hosts");

/** What each list has selected; null, or something gone: its first one. */
export const chosen = {
  hosts: signal<string | null>(null),
  keys: signal<string | null>(null),
  activity: signal<string | null>(null),
};

/** What each list is searched for. */
export const searched = { hosts: signal(""), keys: signal(""), activity: signal("") };

/** Opens `list`, at `id` when given, with nothing filtered out unless `search` says so. */
export function show(list: keyof typeof chosen, id: string | null = null, search = "") {
  searched[list].set(search);
  chosen[list].set(id);
  page.set(list);
}

/** The items that have every word of `search` somewhere in what `text` says of them. */
export function matching<T>(items: T[], search: string, text: (item: T) => (string | null | undefined)[]): T[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return items;
  return items.filter((item) => {
    const all = text(item).join("\n").toLowerCase();
    return words.every((word) => all.includes(word));
  });
}
