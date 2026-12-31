// What a paste into a terminal sends. A program that asked for it gets the paste between two marks,
// and does not run its lines as if they were typed.
const START = "\x1b[200~";
const END = "\x1b[201~";

/** Follows one program's output for whether it wants the marks. */
export function pastes() {
  let marked = false;
  // The start of a sequence that the next output goes on with.
  let cut = "";
  return {
    see(output: string) {
      const text = cut + output;
      for (const [, modes, set] of text.matchAll(/\x1b\[\?([\d;]+)([hl])/g)) {
        if (modes.split(";").includes("2004")) marked = set === "h";
      }
      cut = /\x1b(?:\[(?:\?[\d;]{0,40})?)?$/.exec(text)?.[0] ?? "";
    },
    /** `text` as it is sent. A mark inside it would end the paste early, and run the rest. */
    wrap(text: string) {
      let plain = text.replace(/\r\n?|\n/g, "\r");
      while (plain.includes(START) || plain.includes(END)) plain = plain.replaceAll(START, "").replaceAll(END, "");
      return marked ? START + plain + END : plain;
    },
  };
}
