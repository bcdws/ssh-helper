import { token } from "nsh";
import { Terminal as Base, type TerminalRef } from "nsh/base";

export type { TerminalRef };

/** A program's screen, on the dark ground commands have everywhere, in both schemes. */
export function Terminal(props: {
  label: string;
  ref: (terminal: TerminalRef) => void;
  /** It takes no keys now. What it shows stays, to read and copy. */
  ended: boolean;
  onData: (text: string) => void;
  onResize: (size: { cols: number; rows: number }) => void;
}) {
  return (
    <Base
      ref={props.ref}
      accessibilityLabel={props.label}
      readOnly={props.ended}
      scrollback={5000}
      palette={{ foreground: token("terminal-foreground"), background: token("terminal") }}
      cursorClass="bg-terminal-prompt/70"
      onData={({ data }) => props.onData(data)}
      onResize={({ cols, rows }) => props.onResize({ cols, rows })}
      class="min-h-0 flex-1 bg-terminal py-2 ps-3 pe-1"
    />
  );
}
