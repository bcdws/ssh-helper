import { signal, Text, View } from "nsh";
import { call, reason } from "../core/store";
import type { Found } from "../core/types";
import { Button, Checkbox, Dialog, notify, Spinner } from "../ui";

/** Hosts of `~/.ssh/config`, here and in running WSL distributions. */
export function Import(props: { onClose: () => void }) {
  const found = signal<Found[] | null>(null);
  const chosen = signal<ReadonlySet<number>>(new Set());
  const failure = signal<string | null>(null);
  const busy = signal(false);
  call("import.scan", {}).then(
    (list) => {
      found.set(list);
      chosen.set(new Set(list.filter((host) => !host.exists && !host.site).map((host) => host.index)));
    },
    (error) => failure.set(reason(error)),
  );
  const choose = (index: number, on: boolean) =>
    chosen.update((set) => new Set(on ? [...set, index] : [...set].filter((other) => other !== index)));
  const apply = async () => {
    if (busy()) return;
    busy.set(true);
    try {
      const { added, keys, warnings } = await call("import.apply", { items: [...chosen()] });
      props.onClose();
      notify("ok", `已导入 ${[added && `${added} 台主机`, keys && `${keys} 把代码网站的密钥`].filter(Boolean).join("、") || "0 台主机"}`);
      for (const warning of warnings.slice(0, 3)) notify("error", warning);
    } catch (error) {
      failure.set(reason(error));
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="从 SSH 配置导入"
      description="读取 ~/.ssh/config 和其中用到的私钥，不会改动这些文件。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={apply} loading={busy()} disabled={chosen().size === 0}>
            {chosen().size ? `导入 ${chosen().size} 项` : "导入"}
          </Button>
        </>
      }
    >
      <If when={failure()}>
        <Text class="text-sm text-destructive">{failure()}</Text>
      </If>
      <If when={!found() && !failure()}>
        <View class="items-center py-6">
          <Spinner />
        </View>
      </If>
      <If when={found()?.length === 0}>
        <Text class="text-sm text-muted-foreground">没有找到可以导入的主机。</Text>
      </If>
      <View class="gap-3">
        <Each of={found() ?? []} key={(host) => host.index}>
          {(host) => (
            <Checkbox
              label={host().alias}
              detail={host().site ? `代码网站，只导入密钥 · ${host().source}${host().exists ? " · 密钥已保存" : ""}` : `${host().user}@${host().host}:${host().port} · ${host().source}${host().jump ? ` · 经 ${host().jump}` : ""}${host().savedAs ? ` · 已导入为 ${host().savedAs}` : host().exists ? " · 已有同名主机" : ""}`}
              checked={chosen().has(host().index)}
              disabled={host().exists}
              onChange={(on) => choose(host().index, on)}
            />
          )}
        </Each>
      </View>
    </Dialog>
  );
}
