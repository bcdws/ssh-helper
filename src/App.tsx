// The windows and the tray. The core outlives both windows.
import { effect, signal, untracked, View } from "nsh";
import { Application, Tray, Window } from "nsh/desktop";
import { ApprovalWindow } from "./ApprovalWindow";
import { call, vault, waiting } from "./core/store";
import { closeTerminals } from "./core/terminals";
import { startChecking, update, updateShown } from "./core/updates";
import { Gate } from "./pages/Gate";
import { Shell } from "./Shell";
import { TerminalWindows } from "./TerminalWindow";
import { Toaster } from "./ui";

function Main() {
  return (
    <View class="flex-1 bg-background">
      <Shell />
      <Toaster />
    </View>
  );
}

function Locked() {
  return (
    <View>
      <Gate />
      <Toaster />
    </View>
  );
}

type Name = "main" | "gate";

export function App() {
  const shown = signal(true);
  // One of the two: the small one until the vault opens.
  const fitting = (): Name => (vault() === "open" ? "main" : "gate");
  const current = signal<{ name: Name; activate: boolean }>({ name: fitting(), activate: true });
  const show = () => {
    current.update(({ name }) => ({ name, activate: true }));
    shown.set(true);
    Window.get(current().name)?.focus();
  };
  let before = vault();
  effect(() => {
    const state = vault();
    const name = fitting();
    untracked(() => {
      const known = before !== null && state !== null;
      before = state;
      // Nobody reads on in what they showed. When the core went away, they say so themselves.
      if (state && state !== "open") closeTerminals();
      if (name === current().name) return;
      // Locked by itself, or unlocked in the approval window, while the user is elsewhere: no window comes up over that.
      const used = !known || !!Window.get(current().name)?.state()?.focused;
      if (!used) shown.set(false);
      current.set({ name, activate: used });
    });
  });
  const open = (name: Name) => shown() && current().name === name;
  const follow = (name: Name) => ({ open }: { open: boolean }) => current().name === name && shown.set(open);
  Application.on("reopen", show);
  void startChecking();
  effect(() => {
    const count = waiting().length;
    const open = vault() === "open";
    // No `icon`: it is the program's own then. An SVG given here is drawn in one color, black or white.
    Tray.set({
      tooltip: count ? `SSH Helper：${count} 个请求等待批准` : open ? "SSH Helper" : "SSH Helper（已锁定）",
      onClick: show,
      menu: [
        { label: "打开 SSH Helper", onSelect: show },
        { label: "锁定", disabled: !open, onSelect: () => void call("vault.lock", {}).catch(() => {}) },
        ...(open && update() ? [{ label: `更新到 ${update()!.version}…`, onSelect: () => (updateShown.set(true), show()) }] : []),
        { type: "separator" },
        { label: "退出", onSelect: () => Application.quit() },
      ],
    });
  });
  return (
    <>
      {/* The first to open; nsh.json has the same for its first frame. */}
      <Window
        id="gate"
        title="SSH Helper"
        open={open("gate")}
        onOpenChange={follow("gate")}
        activate={current().activate}
        defaultSize={{ width: 400, height: 340 }}
        defaultPosition="center"
        sizeToContent="height"
        resizable={false}
        minimizable={false}
        maximizable={false}
        titleBar={{ style: "hidden", height: 48 }}
      >
        {Locked}
      </Window>
      <Window
        id="main"
        title="SSH Helper"
        open={open("main")}
        onOpenChange={follow("main")}
        activate={current().activate}
        defaultSize={{ width: 1040, height: 680 }}
        defaultPosition="center"
        minSize={{ width: 760, height: 520 }}
        titleBar={{ style: "hidden", height: 48 }}
        restoreBounds
      >
        {Main}
      </Window>
      <TerminalWindows />
      <ApprovalWindow />
    </>
  );
}
