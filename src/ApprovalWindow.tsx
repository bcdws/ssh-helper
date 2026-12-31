// Asks for one request at a time, over the other windows and without taking the focus.
import { signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { displays, Window } from "nsh/desktop";
import { waiting } from "./core/store";
import { Request } from "./pages/Request";
import { Brand } from "./ui";

const ID = "approval";
const WIDTH = 480;
/** Until its content is laid out. */
const HEIGHT = 320;
const MARGIN = 16;

// Closing it puts off what it showed; a later request opens it again.
const putOff = signal(0);
const queue = () => waiting().filter((entry) => entry.id > putOff());

/** The bottom right corner of the main display, for a window of this height. */
function corner(height: number) {
  const display = displays().find((one) => one.primary) ?? displays()[0];
  if (!display) return undefined;
  const { origin, size } = display.visibleBounds;
  return { x: origin.x + size.width - WIDTH - MARGIN, y: Math.max(origin.y, origin.y + size.height - height - MARGIN) };
}

/** The window grows downwards with its content: moves it up so that its end, with the buttons, stays on the screen. */
function fit(height: number) {
  const window = Window.get(ID);
  const home = corner(height);
  if (!window || !home) return;
  const state = window.state();
  const at = state?.bounds.origin;
  if (!at || !state.display || Math.abs(at.x - home.x) <= MARGIN) return window.setBounds({ origin: home });
  // The user dragged it away: it stays there as long as it fits.
  const { origin, size } = state.display.visibleBounds;
  const y = Math.max(origin.y, origin.y + size.height - height - MARGIN);
  if (at.y > y) window.setBounds({ origin: { y } });
}

function Content() {
  return (
    <View class="border border-border bg-background" onLayout={({ bounds }) => fit(bounds.size.height)}>
      <TitleBar class="h-10">
        <View class="min-w-0 flex-1 flex-row items-center gap-2 px-5">
          <Brand />
          <Text class="flex-1 text-xs text-muted-foreground">
            {queue().length > 1 ? `SSH Helper · 后面还有 ${queue().length - 1} 个` : "SSH Helper"}
          </Text>
        </View>
      </TitleBar>
      <View class="px-5 pt-2 pb-5">
        <Each of={queue().slice(0, 1)} key={(entry) => entry.id}>
          {(entry) => <Request entry={entry()} />}
        </Each>
      </View>
    </View>
  );
}

export function ApprovalWindow() {
  return (
    <Window
      id={ID}
      kind="panel"
      title="SSH Helper 审批"
      open={queue().length > 0}
      onOpenChange={({ open }) => {
        if (!open) putOff.set(Math.max(0, ...waiting().map((entry) => entry.id)));
      }}
      activate={false}
      level="floating"
      workspaces="all"
      resizable={false}
      minimizable={false}
      maximizable={false}
      titleBar={{ style: "hidden", height: 40 }}
      minSize={null}
      defaultSize={{ width: WIDTH, height: HEIGHT }}
      sizeToContent="height"
      defaultPosition={corner(HEIGHT)}
    >
      {Content}
    </Window>
  );
}
