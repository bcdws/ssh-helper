import { computed, signal, Text, View } from "nsh";
import { activity, call, hosts, keys, reason } from "../core/store";
import { openTerminal } from "../core/terminals";
import { took } from "../core/text";
import type { AuthKind, Host } from "../core/types";
import { chosen, matching, searched, show } from "../core/view";
import {
  type Action, AddMenu, Button, Card, confirm, CopyButton, Detail, Dot, type DotTone, Empty, Fact, Icon, keyLabel, Link,
  ListRow, Mark, MoreMenu, NoMatch, Notice, notify, Pill, Row, Rows, Section, shortcut, Split, Switch, Tile, Value,
} from "../ui";
import { action } from "../ui/action";
import { EventLine } from "./Activity";
import { HostForm } from "./HostForm";
import { Import } from "./Import";

const STATE: Record<Host["state"], { tone: DotTone; text: string }> = {
  idle: { tone: "muted", text: "未连接" },
  connecting: { tone: "warning", text: "连接中" },
  ready: { tone: "success", text: "已连接" },
  down: { tone: "destructive", text: "连接失败" },
};
const AUTH: Record<AuthKind, string> = { key: "密钥", password: "密码", agent: "本机的 ssh-agent" };
const RECENT = 5;

const place = (host: Host) => `${host.user}@${host.host}:${host.port}`;
const stateText = (host: Host) => (host.running ? `${host.running} 个命令运行中` : STATE[host.state].text);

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

/** What can be done with a host, wherever it is offered. */
function commands(host: () => Host) {
  return {
    hide: action((hidden: boolean) => call("host.hide", { id: host().id, hidden })),
    terminal: action(async () => openTerminal(host())),
    disconnect: action(() => call("host.disconnect", { id: host().id })),
    remove: action(async () => {
      const { id, alias, keyId } = host();
      const description = `只删除这里的记录，不影响服务器和本机的 SSH 配置。${keyId ? "密钥仍留在保险库里。" : ""}`;
      if (await confirm({ title: `删除 ${alias}？`, description, action: "删除" })) await call("host.delete", { id });
    }),
  };
}
const disconnecting = (host: Host, run: () => void): Action => ({ label: "断开连接", icon: "plug", onSelect: run, disabled: host.state !== "ready" });
const opening = (run: () => void): Action => ({ label: "打开终端", icon: "terminal", onSelect: run });
const removing = (run: () => void): Action => ({ label: "删除…", icon: "trash", onSelect: run, destructive: true });

function HostRow(props: { host: Host; selected: boolean; onEdit: () => void }) {
  const { hide, terminal, disconnect, remove } = commands(() => props.host);
  return (
    <ListRow
      name={props.host.alias}
      about={[place(props.host), stateText(props.host), props.host.hidden && "对 AI 隐藏"].filter(Boolean).join("，")}
      selected={props.selected}
      onPress={() => chosen.hosts.set(props.host.id)}
      actions={[
        opening(terminal.start),
        { label: "编辑…", icon: "pencil", onSelect: props.onEdit },
        props.host.hidden
          ? { label: "让 AI 看到", icon: "eye", onSelect: () => void hide.start(false) }
          : { label: "对 AI 隐藏", icon: "eyeOff", onSelect: () => void hide.start(true) },
        disconnecting(props.host, disconnect.start),
        removing(remove.start),
      ]}
    >
      <Tile icon="server" tone={STATE[props.host.state].tone} busy={props.host.state === "connecting"} />
      <View class="min-w-0 flex-1 gap-0.5">
        <View class="flex-row items-center gap-1.5">
          <Text class="min-w-0 shrink truncate text-sm font-medium text-foreground">{props.host.alias}</Text>
          <If when={props.host.hidden}>
            <Mark label="对 AI 隐藏">
              <Icon name="eyeOff" tone="muted" size="sm" />
            </Mark>
          </If>
          <If when={props.host.running > 0}>
            <Mark label={`${props.host.running} 个命令运行中`}>
              <Icon name="terminal" tone="success" size="sm" />
              <Text class="text-xs font-medium text-success tabular-nums">{String(props.host.running)}</Text>
            </Mark>
          </If>
        </View>
        <Text class="truncate font-mono text-xs text-muted-foreground">{`${props.host.user}@${props.host.host}`}</Text>
      </View>
      <If when={props.host.state === "ready"}>
        <Mark label="已连接">
          <Dot tone="success" />
        </Mark>
      </If>
      <If when={props.host.state === "down"}>
        <Mark label={props.host.offered ? "指纹变了" : "连接失败"}>
          <Icon name="warning" tone="destructive" size="sm" />
        </Mark>
      </If>
    </ListRow>
  );
}

function HostDetail(props: { host: Host; onEdit: () => void }) {
  const { hide, terminal, disconnect, remove } = commands(() => props.host);
  const outcome = signal<{ ok: boolean; text: string } | null>(null);
  const test = action(async () => {
    outcome.set(null);
    const { ms } = await call("host.test", { id: props.host.id });
    outcome.set({ ok: true, text: `连接正常，用时 ${took(ms)}` });
  }, (error) => outcome.set({ ok: false, text: reason(error) }));
  // The host itself says why it failed, once.
  const said = () => (outcome()?.ok || !props.host.error ? outcome() : null);
  const jump = () => hosts().find((other) => other.id === props.host.jumpId);
  const key = () => keys().find((one) => one.id === props.host.keyId);
  const recent = () => activity().filter((event) => event.alias === props.host.alias && event.state !== "waiting").slice(0, RECENT);
  return (
    <Detail
      title={props.host.alias}
      icon="server"
      tone={STATE[props.host.state].tone}
      status={<Pill tone={STATE[props.host.state].tone}>{stateText(props.host)}</Pill>}
      under={
        <View class="h-6 flex-row items-center gap-1">
          <Text class="min-w-0 shrink truncate font-mono text-sm text-muted-foreground select-text">{place(props.host)}</Text>
          <CopyButton label="复制地址" text={() => props.host.host} />
        </View>
      }
    >
      <View class="gap-4">
        <If when={props.host.remark}>
          <Text class="text-sm text-foreground select-text">{props.host.remark}</Text>
        </If>
        <If when={props.host.offered}>{(offered) => <ChangedKey id={props.host.id} offered={offered()} />}</If>
        <If when={props.host.error && !props.host.offered}>
          <Notice tone="destructive">
            <Text class="text-sm text-foreground select-text">{props.host.error}</Text>
          </Notice>
        </If>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button icon="terminal" onPress={terminal.start}>
            打开终端
          </Button>
          <Button icon="activity" onPress={test.start} loading={test.busy()}>
            测试连接
          </Button>
          <Button icon="pencil" onPress={props.onEdit}>
            编辑…
          </Button>
          <MoreMenu label={`${props.host.alias} 的更多操作`} actions={[disconnecting(props.host, disconnect.start), removing(remove.start)]} />
          <If when={said()}>
            {(now) => (
              <Text role="status" class={`min-w-0 shrink text-sm ${now().ok ? "text-success" : "text-destructive"}`}>
                {now().text}
              </Text>
            )}
          </If>
        </View>
      </View>
      <Card>
        <Row title="对 AI 可见" help="关闭后不出现在 AI 的主机列表里，也不能使用；仍可当跳板机">
          <Switch label="对 AI 可见" checked={!props.host.hidden} onChange={(on) => void hide.start(!on)} />
        </Row>
      </Card>
      <Section title="连接方式">
        <Card>
          <Fact label="登录">
            <Value>{AUTH[props.host.auth]}</Value>
            <If when={key()}>{(used) => <Link onPress={() => show("keys", used().id)}>{used().name}</Link>}</If>
          </Fact>
          <Fact label="跳板机">
            <If when={jump()} else={<Value>直接连接</Value>}>
              {(through) => <Link onPress={() => show("hosts", through().id)}>{through().alias}</Link>}
            </If>
          </Fact>
          <Fact label="主机指纹">
            <Value mono={!!props.host.hostKey}>{props.host.hostKey ?? "第一次连接成功后记录"}</Value>
          </Fact>
        </Card>
      </Section>
      <Section
        title="最近活动"
        action={
          <If when={recent().length}>
            <Link onPress={() => show("activity", null, props.host.alias)}>全部</Link>
          </If>
        }
      >
        <If when={recent().length} else={<Text class="text-sm text-muted-foreground">还没有活动</Text>}>
          <Card>
            <Each of={recent()} key={(event) => event.id}>
              {(event) => <EventLine event={event()} onPress={() => show("activity", `event-${event().id}`, props.host.alias)} />}
            </Each>
          </Card>
        </If>
      </Section>
    </Detail>
  );
}

export function Hosts() {
  const editing = signal<{ host: Host | null } | null>(null);
  const importing = signal(false);
  const add = () => editing.set({ host: null });
  const scan = () => importing.set(true);
  shortcut("mod+n", add);
  const found = computed(() => matching(hosts(), searched.hosts(), (host) => [host.alias, place(host), host.remark]));
  const current = computed(() => found().find((host) => host.id === chosen.hosts()) ?? found()[0]);
  const edit = (host: Host) => editing.set({ host });
  return (
    <>
      <If
        when={hosts().length}
        else={
          <Detail title="主机" bare>
            <Empty icon="server" title="还没有主机" help="添加主机，再到“客户端”里连接 AI。AI 用别名在上面执行命令、传文件，看不到密码和私钥。">
              <Button icon="download" variant="primary" onPress={scan}>
                从 SSH 配置导入…
              </Button>
              <Button icon="plus" onPress={add}>
                手动添加…
              </Button>
            </Empty>
          </Detail>
        }
      >
        <Split
          title="主机"
          count={hosts().length}
          action={
            <AddMenu
              label="添加主机"
              actions={[
                { label: "手动添加…", icon: "plus", keys: keyLabel("mod+n"), onSelect: add },
                { label: "从 SSH 配置导入…", icon: "download", onSelect: scan },
              ]}
            />
          }
          search={searched.hosts()}
          onSearch={searched.hosts.set}
          searchLabel="搜索主机"
          list={
            <If when={found().length} else={<NoMatch />}>
              <Rows label="主机">
                <Each of={found()} key={(host) => host.id}>
                  {(host) => <HostRow host={host()} selected={current()?.id === host().id} onEdit={() => edit(host())} />}
                </Each>
              </Rows>
            </If>
          }
        >
          <Each of={current() ? [current()!] : []} key={(host) => host.id}>
            {(host) => <HostDetail host={host()} onEdit={() => edit(host())} />}
          </Each>
        </Split>
      </If>
      {editing() ? (
        <HostForm host={editing()!.host} onSaved={(id, isNew) => isNew && show("hosts", id)} onClose={() => editing.set(null)} />
      ) : null}
      {importing() ? <Import onClose={() => importing.set(false)} /> : null}
    </>
  );
}
