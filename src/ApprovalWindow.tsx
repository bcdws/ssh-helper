// Asks for one request at a time, over the other windows and without taking the focus.
import { signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { displays, Window } from "nsh/desktop";
import { waiting } from "./core/store";
import { Request } from "./pages/Approvals";

const WIDTH = 460;
const MARGIN = 16;

// Closing it puts off what it showed; a later request opens it again.
const putOff = signal(0);
const queue = () => waiting().filter((entry) => entry.id > putOff());

function corner() {
  const display = displays().find((one) => one.primary) ?? displays()[0];
  if (!display) return undefined;
  const { origin, size } = display.visibleBounds;
  return { x: origin.x + size.width - WIDTH - MARGIN, y: origin.y + size.height - 320 - MARGIN };
}

function Content() {
  return (
    <View class="border border-border bg-background">
      <TitleBar class="h-10">
        <Text class="flex-1 px-4 text-xs text-muted-foreground">
          {queue().length > 1 ? `SSH Helper · 后面还有 ${queue().length - 1} 个` : "SSH Helper"}
        </Text>
      </TitleBar>
      <View class="px-4 pt-1 pb-4">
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
      id="approval"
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
      defaultSize={{ width: WIDTH, height: 320 }}
      sizeToContent="height"
      defaultPosition={corner()}
    >
      {Content}
    </Window>
  );
}
