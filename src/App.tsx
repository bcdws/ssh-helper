// The windows and the tray. The core outlives both windows.
import { effect, signal, View } from "nsh";
import { Application, Tray, Window } from "nsh/desktop";
import { ApprovalWindow } from "./ApprovalWindow";
import { call, vault, waiting } from "./core/store";
import { startChecking, update, updateShown } from "./core/updates";
import { Gate } from "./pages/Gate";
import { Shell } from "./Shell";
import { Toaster } from "./ui";

function Main() {
  return (
    <View class="flex-1 bg-background">
      <If when={vault() === "open"} else={<Gate />}>
        <Shell />
      </If>
      <Toaster />
    </View>
  );
}

export function App() {
  const shown = signal(true);
  const show = () => {
    shown.set(true);
    Window.get("main")?.focus();
  };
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
      {/* nsh.json sets these for the first opening only; one from the tray needs them here. */}
      <Window
        id="main"
        title="SSH Helper"
        open={shown()}
        onOpenChange={({ open }) => shown.set(open)}
        defaultSize={{ width: 960, height: 640 }}
        defaultPosition="center"
        minSize={{ width: 720, height: 480 }}
        titleBar={{ style: "hidden", height: 48 }}
        restoreBounds
      >
        {Main}
      </Window>
      <ApprovalWindow />
    </>
  );
}
