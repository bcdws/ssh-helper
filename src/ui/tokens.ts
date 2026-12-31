// Class sets shared by the components, so every control answers the same way.

/** Outside the border, only when the keyboard moved the focus. */
export const focusRing = "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring";

/** Hover washes and presses. */
export const press =
  "transition duration-[120ms] ease-out active:scale-[0.97] motion-reduce:active:scale-100 disabled:opacity-50";

/** On the dark ground of a command, in both schemes. */
export const onTerminal = "hover:bg-terminal-hover active:bg-terminal-hover";

/** What an icon means, or its keys. */
export const tooltip = {
  class: "rounded-sm bg-foreground px-2 py-1 transition-opacity duration-[120ms]",
  startingClass: "opacity-0",
  endingClass: "opacity-0",
};

/** Menus and lists. */
export const popup =
  "rounded-lg border border-border bg-popover p-1 shadow-lg transition-all duration-[160ms] ease-out motion-reduce:transition-none";
export const popupStarting = "opacity-0 -translate-y-1";
export const popupEnding = "opacity-0";

export const popupItem =
  "min-h-8 flex-row items-center gap-2 rounded-(--radius) px-2.5 hover:bg-accent focus:bg-accent active:bg-accent-active disabled:opacity-50";

/** The frame of inputs and select triggers. */
export const field = "h-8 rounded-(--radius) border px-2.5 text-sm text-foreground";
export const fieldBorder = (invalid: boolean) =>
  invalid ? "border-destructive" : "border-input hover:border-muted-foreground focus-visible:border-ring";
