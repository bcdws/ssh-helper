// A shell on a host, for the user to type in. The AI neither sees nor reaches it.
import { cleanup, Clipboard, keymap, signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { Window } from "nsh/desktop";
import { pastes } from "./core/paste";
import { call, codeOf, listen, reason, tell } from "./core/store";
import { closeTerminal, nextTerm, type Terminal as Opened, terminals } from "./core/terminals";
import { Button, Icon, Spinner, Terminal, type TerminalRef } from "./ui";

// What a program that was cut off may have left on: another screen, the mouse, pastes in brackets, a hidden cursor, colors.
const TIDY = "\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?25h\x1b[0m\r\n";

type State = { is: "connecting" | "open" } | { is: "ended"; text: string };
type Size = { cols: number; rows: number };

function Content(props: { terminal: Opened }) {
  const { id, host, alias, place } = props.terminal;
  const state = signal<State>({ is: "connecting" });
  let screen: TerminalRef | undefined;
  let size: Size | undefined;
  // What the connection there is now does with keys, another size, and the window closing.
  let send = (_text: string) => {};
  let paste = (_text: string) => {};
  let fit = () => {};
  let leave = () => {};
  cleanup(() => leave());
  // Ctrl+V too, as in Windows' own terminal. Ctrl+C copies what is selected, and else stops the program: the component's own.
  for (const keys of ["ctrl+v", "ctrl+shift+v", "shift+insert"]) {
    keymap.bind(keys, async () => paste((await Clipboard.readText()) ?? ""), { when: "always", overFocused: true });
  }

  const connect = async ({ cols, rows }: Size) => {
    const term = nextTerm();
    const pasting = pastes();
    let open = false;
    let typed = false;
    let left = false;
    const over = (text: string) => {
      stop();
      open = false;
      screen?.write(TIDY);
      state.set({ is: "ended", text });
    };
    const stop = listen(term, ({ text, end }) => {
      if (text !== undefined) {
        screen?.write(text);
        pasting.see(text);
        tell("term.taken", { term });
      }
      if (!end) return;
      // `exit` closes the window. A shell that ended by itself, such as a login that is not allowed, stays to be read.
      if (!end.lost && typed) closeTerminal(id);
      else over(end.lost ? "连接已断开" : `会话已结束${end.code ? `，退出码 ${end.code}` : ""}`);
    });
    send = (text) => {
      if (!open) return;
      typed = true;
      tell("term.input", { term, text });
    };
    paste = (text) => {
      if (text) send(pasting.wrap(text));
    };
    fit = () => {
      if (open && size) tell("term.size", { term, ...size });
    };
    leave = () => {
      left = true;
      stop();
      tell("term.close", { term });
    };
    state.set({ is: "connecting" });
    screen?.focus();
    try {
      await call("term.open", { term, id: host, cols, rows });
      // The window closed before there was anything to close.
      if (left) return tell("term.close", { term });
      // It may have ended already.
      if (state().is !== "connecting") return;
      open = true;
      state.set({ is: "open" });
      if (size?.cols !== cols || size.rows !== rows) fit();
    } catch (error) {
      if (left || state().is !== "connecting") return;
      over(codeOf(error) === "host_key_mismatch" ? "主机指纹和已信任的不一样，请到主机详情里核对" : reason(error));
    }
  };
  const resized = (next: Size) => {
    const first = !size;
    size = next;
    if (first) void connect(next);
    else fit();
  };

  return (
    <View class="flex-1 bg-terminal">
      <TitleBar class="h-10 border-b border-border bg-sidebar">
        <View class="min-w-0 flex-1 flex-row items-center gap-2 px-3">
          <Icon name="terminal" tone="primary" />
          <Text class="min-w-0 shrink truncate text-sm font-semibold text-sidebar-foreground">{alias}</Text>
          <Text class="min-w-0 shrink truncate font-mono text-xs text-muted-foreground">{place}</Text>
        </View>
      </TitleBar>
      <Terminal
        label={`${alias} 的终端`}
        ref={(terminal) => {
          screen = terminal;
        }}
        ended={state().is === "ended"}
        onData={(text) => send(text)}
        onResize={resized}
      />
      <If when={state().is === "connecting"}>
        <View class="absolute right-4 bottom-3 flex-row items-center gap-2 pointer-events-none">
          <Spinner size="sm" tone="terminal" />
          <Text role="status" class="text-sm text-terminal-muted">正在连接…</Text>
        </View>
      </If>
      {(() => {
        const now = state();
        return now.is === "ended" ? (
          <View class="min-h-12 flex-row items-center gap-2 border-t border-border bg-background px-4 py-2">
            <Text role="status" class="min-w-0 flex-1 text-sm text-foreground">{now.text}</Text>
            <Button onPress={() => closeTerminal(id)}>关闭</Button>
            <Button variant="primary" onPress={() => void connect(size!)}>
              重新连接
            </Button>
          </View>
        ) : null;
      })()}
    </View>
  );
}

export function TerminalWindows() {
  return (
    <Each of={terminals()} key={(terminal) => terminal.id}>
      {(terminal) => (
        <Window
          id={`terminal-${terminal().id}`}
          title={`${terminal().alias} - 终端`}
          onOpenChange={({ open }) => {
            if (!open) closeTerminal(terminal().id);
          }}
          defaultSize={{ width: 860, height: 540 }}
          minSize={{ width: 420, height: 260 }}
          titleBar={{ style: "hidden", height: 40 }}
        >
          {() => <Content terminal={terminal()} />}
        </Window>
      )}
    </Each>
  );
}
