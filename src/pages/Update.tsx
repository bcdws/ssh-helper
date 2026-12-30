// A newer version: what changed, then download, replace and start again.
import { cleanup, openUrl, Scroll, signal, Text, View } from "nsh";
import { activity, reason } from "../core/store";
import { install, update, updater, updateShown } from "../core/updates";
import { Button, Dialog, Notice, notify, Progress } from "../ui";

export function Update() {
  // The dialog keeps the one it was opened for.
  const next = update()!;
  const part = signal<number | null>(null);
  const failure = signal<string | null>(null);
  const running = () => activity().filter((event) => event.state === "running").length;
  const cancel = new AbortController();
  cleanup(() => cancel.abort());
  const close = () => updateShown.set(false);
  const go = async () => {
    if (part() !== null) return;
    if (!next.canInstall) {
      await openUrl(next.url).catch((error) => failure.set(reason(error)));
      return;
    }
    failure.set(null);
    part.set(0);
    try {
      await updater.download((value) => part.set(value), cancel.signal);
    } catch (error) {
      if (cancel.signal.aborted) return;
      part.set(null);
      return failure.set(`下载失败：${reason(error)}`);
    }
    if (cancel.signal.aborted) return;
    close();
    // The vault is locked by now, and this dialog gone.
    install().catch((error) => notify("error", `更新失败，仍是原来的版本：${reason(error)}`));
  };
  return (
    <Dialog
      open
      onClose={close}
      title={`更新到 ${next.version}`}
      description={updater.version() ? `现在是 ${updater.version()}` : undefined}
      footer={
        <>
          <Button onPress={close}>{part() === null ? "以后再说" : "取消"}</Button>
          <Button variant="primary" onPress={go} loading={part() !== null}>
            {next.canInstall ? "更新并重启" : "打开下载页面"}
          </Button>
        </>
      }
    >
      <If when={next.notes?.trim()}>
        {(notes) => (
          <Scroll class="max-h-60 min-h-0 shrink rounded-(--radius) border border-border bg-muted" contentClass="p-3">
            <Text class="text-sm text-foreground select-text">{notes()}</Text>
          </Scroll>
        )}
      </If>
      <If when={next.canInstall}>
        <Notice tone="warning">
          <Text class="text-sm text-foreground">
            {running()
              ? `现在有 ${running()} 个操作正在执行，重启会中断它们。重启后要重新输入主密码。`
              : "重启会断开所有连接，之后要重新输入主密码。"}
          </Text>
        </Notice>
      </If>
      <If when={part() !== null}>
        <View class="gap-1.5">
          <Progress label="下载进度" value={part() ?? 0} />
          <Text class="text-xs text-muted-foreground tabular-nums">{`已下载 ${Math.floor((part() ?? 0) * 100)}%`}</Text>
        </View>
      </If>
      <If when={failure()}>
        <Text class="text-sm text-destructive">{failure()}</Text>
      </If>
    </Dialog>
  );
}
