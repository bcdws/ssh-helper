import { signal, Text, View } from "nsh";
import { call, reason } from "../core/store";
import type { Found } from "../core/types";
import { Checkbox, Dialog, notify, Spinner } from "../ui";
import { action } from "../ui/action";

const about = (host: Found) =>
  host.site
    ? host.source
    : [`${host.user}@${host.host}:${host.port}`, host.source, host.jump && `经 ${host.jump}`].filter(Boolean).join(" · ");
const saved = (host: Found) => (host.site ? "密钥已保存" : host.savedAs ? `已导入为 ${host.savedAs}` : "已有同名主机");

/** Hosts of `~/.ssh/config`, here and in running WSL distributions. */
export function Import(props: { onClose: () => void }) {
  const found = signal<Found[] | null>(null);
  const chosen = signal<ReadonlySet<number>>(new Set());
  const failure = signal<string | null>(null);
  call("import.scan", {}).then(
    (list) => {
      found.set(list);
      chosen.set(new Set(list.filter((host) => !host.exists && !host.site).map((host) => host.index)));
    },
    (error) => failure.set(reason(error)),
  );
  const choose = (hosts: Found[], on: boolean) =>
    chosen.update((set) => {
      const next = new Set(set);
      for (const { index } of hosts) on ? next.add(index) : next.delete(index);
      return next;
    });
  const apply = action(async () => {
    const { added, keys, warnings } = await call("import.apply", { items: [...chosen()] });
    props.onClose();
    notify("ok", `已导入 ${[added && `${added} 台主机`, keys && `${keys} 把代码网站的密钥`].filter(Boolean).join("、") || "0 台主机"}`);
    for (const warning of warnings.slice(0, 3)) notify("error", warning);
  }, (error) => failure.set(reason(error)));
  const fresh = (site: boolean) => (found() ?? []).filter((host) => !host.exists && host.site === site);
  const known = () => (found() ?? []).filter((host) => host.exists);

  function Group(group: { title: string; items: Found[] }) {
    const count = () => group.items.filter((host) => chosen().has(host.index)).length;
    return (
      <If when={group.items.length}>
        <View class="gap-3">
          <Checkbox
            label={group.title}
            checked={count() === group.items.length}
            partly={count() > 0 && count() < group.items.length}
            onChange={() => choose(group.items, count() < group.items.length)}
          />
          <View class="gap-3 ps-6">
            <Each of={group.items} key={(host) => host.index}>
              {(host) => (
                <Checkbox
                  label={host().alias}
                  detail={about(host())}
                  warning={host().proxy && !host().site ? "用了 ProxyCommand，导入后要手动设置" : null}
                  checked={chosen().has(host().index)}
                  onChange={(on) => choose([host()], on)}
                />
              )}
            </Each>
          </View>
        </View>
      </If>
    );
  }
  return (
    <Dialog
      wide
      onClose={props.onClose}
      title="从 SSH 配置导入"
      description="读取 ~/.ssh/config 和其中用到的私钥，不会改动这些文件。"
      action={chosen().size ? `导入 ${chosen().size} 项` : "导入"}
      onAction={apply.start}
      busy={apply.busy()}
      disabled={chosen().size === 0}
      error={failure()}
    >
      <If when={!found() && !failure()}>
        <View class="items-center py-6">
          <Spinner />
        </View>
      </If>
      <If when={found() && !fresh(false).length && !fresh(true).length}>
        <Text class="text-sm text-muted-foreground">{known().length ? "配置里的都已经导入过了。" : "没有找到可以导入的主机。"}</Text>
      </If>
      <Group title="主机" items={fresh(false)} />
      <Group title="代码网站（只导入密钥）" items={fresh(true)} />
      <If when={known().length}>
        <View class="gap-1.5 border-t border-border pt-4">
          <Text class="text-sm text-muted-foreground">不用再导入的</Text>
          <Each of={known()} key={(host) => host.index}>
            {(host) => <Text class="text-xs text-muted-foreground">{`${host().alias} · ${host().source} · ${saved(host())}`}</Text>}
          </Each>
        </View>
      </If>
    </Dialog>
  );
}
