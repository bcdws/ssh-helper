import { signal, Text, View } from "nsh";
import { call, hosts } from "../core/store";
import type { Host } from "../core/types";
import { Badge, Button, Card, confirm, Dot, Empty, IconButton, MoreMenu, Notice, notify, Page, Spinner } from "../ui";
import { action } from "../ui/action";
import { Delete } from "./Delete";
import { HostForm } from "./HostForm";
import { Import } from "./Import";

const STATE = {
  idle: { tone: "muted", text: "未连接" },
  connecting: { tone: "warning", text: "连接中" },
  ready: { tone: "success", text: "已连接" },
  down: { tone: "destructive", text: "连接失败" },
} as const;

/** The server showed another key than the trusted one: the user compares and decides. */
function ChangedKey(props: { id: string; offered: NonNullable<Host["offered"]> }) {
  const trust = action(async () => {
    const { alias, fingerprint } = props.offered;
    const sure = await confirm({
      title: `信任 ${alias} 的新指纹？`,
      description: "只有在你知道服务器重装过或换过密钥时才这样做，否则可能有人在冒充它。",
      code: fingerprint,
      action: "信任",
    });
    if (sure) await call("host.trust", { id: props.id, fingerprint });
  });
  return (
    <Notice tone="destructive">
      <Text class="text-sm text-foreground">{`${props.offered.alias} 的主机指纹和已信任的不一样，已拒绝连接。`}</Text>
      <View class="gap-0.5">
        <Text class="font-mono text-xs text-muted-foreground select-text">{`已信任 ${props.offered.expected.join("，") || "—"}`}</Text>
        <Text class="font-mono text-xs text-foreground select-text">{`现在是 ${props.offered.fingerprint}`}</Text>
      </View>
      <Button size="sm" class="self-start" onPress={trust.start} loading={trust.busy()}>
        信任新指纹…
      </Button>
    </Notice>
  );
}

function HostRow(props: { host: Host; onEdit: () => void }) {
  const jump = () => hosts().find((other) => other.id === props.host.jumpId)?.alias;
  const state = () => STATE[props.host.state];
  const test = action(async () => {
    const { ms } = await call("host.test", { id: props.host.id });
    notify("ok", `${props.host.alias} 连接正常，用时 ${ms} 毫秒`);
  });
  const { id } = props.host;
  const removing = signal(false);
  const hide = action(() => call("host.hide", { id, hidden: !props.host.hidden }));
  const disconnect = action(() => call("host.disconnect", { id: props.host.id }));
  return (
    <View class="gap-3 border-t border-border px-4 py-3 first:border-t-0">
      <View class="flex-row items-center gap-3">
        <View class="size-4 items-center justify-center" accessibilityLabel={state().text}>
          <If when={props.host.state === "connecting"} else={<Dot tone={state().tone} />}>
            <Spinner size="sm" />
          </If>
        </View>
        <View class="min-w-0 flex-1 gap-0.5">
          <View class="flex-row items-center gap-2">
            <Text class="shrink truncate text-sm font-medium text-foreground">{props.host.alias}</Text>
            <If when={props.host.hidden}>
              <Badge>对 AI 隐藏</Badge>
            </If>
            <If when={props.host.running > 0}>
              <Badge>{`${props.host.running} 个命令运行中`}</Badge>
            </If>
          </View>
          <Text class="truncate font-mono text-xs text-muted-foreground">
            {`${props.host.user}@${props.host.host}:${props.host.port}${jump() ? ` 经 ${jump()}` : ""}`}
          </Text>
          <If when={props.host.remark}>
            <Text class="truncate text-xs text-muted-foreground">{props.host.remark}</Text>
          </If>
          <If when={props.host.error && !props.host.offered}>
            <Text class="text-xs text-destructive">{props.host.error}</Text>
          </If>
        </View>
        <Button size="sm" onPress={test.start} loading={test.busy()}>
          测试
        </Button>
        <IconButton
          icon={props.host.hidden ? "eyeOff" : "eye"}
          label={props.host.hidden ? `让 AI 看到 ${props.host.alias}` : `对 AI 隐藏 ${props.host.alias}`}
          onPress={hide.start}
        />
        <IconButton icon="pencil" label={`编辑 ${props.host.alias}`} onPress={props.onEdit} />
        <MoreMenu
          label={`${props.host.alias} 的更多操作`}
          actions={[
            { label: "断开连接", icon: "plug", onSelect: disconnect.start, disabled: props.host.state !== "ready" },
            { label: "删除…", icon: "trash", onSelect: () => removing.set(true), destructive: true },
          ]}
        />
      </View>
      <If when={props.host.offered}>{(offered) => <ChangedKey id={props.host.id} offered={offered()} />}</If>
      {removing() ? (
        <Delete
          title={`删除 ${props.host.alias}？`}
          description={props.host.keyId ? "只删除这里的记录，不影响服务器。密钥仍留在保险库里。" : "只删除这里的记录，不影响服务器。"}
          keyId={props.host.keyId}
          run={(files) => call("host.delete", { id, files })}
          onClose={() => removing.set(false)}
        />
      ) : null}
    </View>
  );
}

export function Hosts() {
  const editing = signal<{ host: Host | null } | null>(null);
  const importing = signal(false);
  const add = () => editing.set({ host: null });
  const actions = () => (
    <>
      <Button icon="download" onPress={() => importing.set(true)}>
        导入…
      </Button>
      <Button icon="plus" variant="primary" onPress={add}>
        添加…
      </Button>
    </>
  );
  return (
    <>
      <Page title="主机" detail={hosts().length ? `${hosts().length} 台` : undefined} actions={<If when={hosts().length}>{actions()}</If>}>
        <If when={hosts().length} else={
          <Empty icon="server" title="还没有主机" help="添加后，AI 客户端就能用别名在上面执行命令、传文件。">
            {actions()}
          </Empty>
        }>
          <Card>
            <Each of={hosts()} key={(host) => host.id}>
              {(host) => <HostRow host={host()} onEdit={() => editing.set({ host: host() })} />}
            </Each>
          </Card>
        </If>
      </Page>
      {editing() ? <HostForm host={editing()!.host} onClose={() => editing.set(null)} /> : null}
      {importing() ? <Import onClose={() => importing.set(false)} /> : null}
    </>
  );
}
