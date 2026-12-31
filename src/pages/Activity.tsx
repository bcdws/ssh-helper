// What the AI asks for and what it did: requests to answer first, then the last calls, with the user's own terminals.
import { computed, signal, Text, View } from "nsh";
import { Button as Base } from "nsh/base";
import { activity, approvals, call, hosts } from "../core/store";
import { clock, took } from "../core/text";
import type { Activity as Event, Approval } from "../core/types";
import { chosen, matching, searched, show } from "../core/view";
import {
  Card, Code, Detail, type DotTone, Empty, Fact, Link, ListRow, MoreMenu, NoMatch, Pill, Rows, RowsTitle, Section, Segments, Split,
  Status, Tile, Value,
} from "../ui";
import { action } from "../ui/action";
import { focusRing } from "../ui/tokens";
import { Request, toolIcon, VERB } from "./Request";

const STATE: Record<string, { text: string; tone: DotTone }> = {
  waiting: { text: "等待批准", tone: "warning" },
  running: { text: "执行中", tone: "warning" },
  ok: { text: "完成", tone: "success" },
  failed: { text: "命令失败", tone: "destructive" },
  user_denied: { text: "已拒绝", tone: "muted" },
  approval_pending: { text: "没等到批准", tone: "muted" },
  policy_denied: { text: "被护栏拦下", tone: "destructive" },
  cancelled: { text: "已取消", tone: "muted" },
};
/** A terminal of the user's own: nothing in it is judged. */
const TERMINAL: typeof STATE = { running: { text: "已打开", tone: "success" }, ok: { text: "已关闭", tone: "muted" } };
const stateOf = (event: Event) =>
  (event.tool === "terminal" ? TERMINAL[event.state] : undefined) ?? STATE[event.state] ?? { text: "出错", tone: "destructive" as const };
const wrong = (event: Event) => stateOf(event).tone === "destructive";
const verb = (tool: string) => VERB[tool] ?? tool;

/** One call in a line, where the calls are not the main thing. */
export function EventLine(props: { event: Event; onPress: () => void }) {
  return (
    <Base
      onPress={props.onPress}
      class={`min-h-11 flex-row items-center gap-3 border-t border-border px-4 py-1.5 transition-colors duration-[120ms] first:border-t-0 hover:bg-accent active:bg-accent-active ${focusRing}`}
    >
      <Text class="min-w-0 flex-1 truncate font-mono text-xs text-foreground">{props.event.text}</Text>
      <View class="min-w-24">
        <Status tone={stateOf(props.event).tone}>{stateOf(props.event).text}</Status>
      </View>
      <Text class="min-w-10 text-end text-xs text-muted-foreground tabular-nums">{clock(props.event.at)}</Text>
    </Base>
  );
}

const pick = (id: string) => () => chosen.activity.set(id);
const requestId = (entry: Approval) => `request-${entry.id}`;
const eventId = (event: Event) => `event-${event.id}`;

/** A row's second line. */
function Under(props: { text: (string | false)[]; at: number }) {
  return (
    <View class="flex-row items-center gap-2">
      <Text class="min-w-0 flex-1 truncate text-xs text-muted-foreground">{props.text.filter(Boolean).join(" · ")}</Text>
      <Text class="text-xs text-muted-foreground tabular-nums">{clock(props.at)}</Text>
    </View>
  );
}

function RequestRow(props: { entry: Approval; selected: boolean }) {
  const text = () => props.entry.text || "解锁后才能继续";
  return (
    <ListRow name={text()} about="等待批准" selected={props.selected} onPress={pick(requestId(props.entry))}>
      <Tile icon={props.entry.kind === "unlock" ? "lock" : toolIcon(props.entry.tool)} tone="warning" />
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="truncate font-mono text-xs text-foreground">{text()}</Text>
        <Under text={[props.entry.alias, props.entry.client]} at={props.entry.at} />
      </View>
    </ListRow>
  );
}

function EventRow(props: { event: Event; selected: boolean }) {
  return (
    <ListRow name={props.event.text} about={stateOf(props.event).text} selected={props.selected} onPress={pick(eventId(props.event))}>
      <Tile icon={toolIcon(props.event.tool)} tone={wrong(props.event) ? "destructive" : "muted"} busy={props.event.state === "running" && props.event.tool !== "terminal"} />
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="truncate font-mono text-xs text-foreground">{props.event.text}</Text>
        <Under text={[props.event.alias, props.event.state !== "ok" && stateOf(props.event).text]} at={props.event.at} />
      </View>
    </ListRow>
  );
}

function EventDetail(props: { event: Event }) {
  const host = () => hosts().find((one) => one.alias === props.event.alias);
  return (
    <Detail
      title={verb(props.event.tool)}
      icon={toolIcon(props.event.tool)}
      tone={stateOf(props.event).tone}
      status={<Pill tone={stateOf(props.event).tone}>{stateOf(props.event).text}</Pill>}
      under={<Text class="truncate text-sm text-muted-foreground tabular-nums">{clock(props.event.at, true)}</Text>}
    >
      <Code command={props.event.tool === "ssh_run"} copy={() => props.event.text} label="复制内容">
        {props.event.text}
      </Code>
      <Card>
        <Fact label="主机">
          <If when={host()} else={<Value>{props.event.alias || "—"}</Value>}>
            {(there) => <Link onPress={() => show("hosts", there().id)}>{there().alias}</Link>}
          </If>
        </Fact>
        <Fact label="客户端">
          <Value>{props.event.client}</Value>
        </Fact>
        <If when={props.event.durationMs !== null}>
          <Fact label="用时">
            <Value>{took(props.event.durationMs ?? 0)}</Value>
          </Fact>
        </If>
      </Card>
      <If when={props.event.detail}>
        <Section title={wrong(props.event) ? "原因" : "结果"}>
          <Text class="text-sm text-foreground select-text">{props.event.detail}</Text>
        </Section>
      </If>
    </Detail>
  );
}

const KINDS = [
  { value: "all", title: "全部" },
  { value: "wrong", title: "有问题" },
] as const;

// Kept like the search.
const kind = signal<"all" | "wrong">("all");

export function Activity() {
  const clear = action(() => call("activity.clear", {}));
  // A call that waits is shown as its request.
  const past = computed(() => activity().filter((event) => event.state !== "waiting"));
  const found = computed(() =>
    matching(past(), searched.activity(), (event) => [event.text, event.alias, event.client, event.detail, stateOf(event).text]).filter(
      (event) => kind() === "all" || wrong(event),
    ),
  );
  const request = () => approvals().find((entry) => requestId(entry) === chosen.activity());
  const event = () => found().find((one) => eventId(one) === chosen.activity());
  const shownRequest = computed(() => request() ?? (event() ? undefined : approvals()[0]));
  const shownEvent = computed(() => (shownRequest() ? undefined : (event() ?? found()[0])));
  return (
    <If
      when={approvals().length + past().length}
      else={
        <Detail title="活动" bare>
          <Empty icon="activity" title="还没有活动" help="AI 要执行命令或传文件时会先弹窗问你，也会出现在这里。做过的事留在这里备查，密码等敏感内容已遮住。" />
        </Detail>
      }
    >
      <Split
        title="活动"
        action={<MoreMenu label="活动的更多操作" actions={[{ label: "清空记录", icon: "trash", onSelect: clear.start, disabled: !past().length }]} />}
        search={searched.activity()}
        onSearch={searched.activity.set}
        searchLabel="搜索命令、主机"
        filter={<Segments label="显示" options={KINDS} value={kind()} onChange={kind.set} />}
        list={
          <Rows label="活动">
            <If when={approvals().length}>
              <RowsTitle>等待批准</RowsTitle>
            </If>
            <Each of={approvals()} key={(entry) => entry.id}>
              {(entry) => <RequestRow entry={entry()} selected={shownRequest()?.id === entry().id} />}
            </Each>
            <If when={approvals().length && past().length}>
              <RowsTitle>记录</RowsTitle>
            </If>
            <Each of={found()} key={(one) => one.id}>
              {(one) => <EventRow event={one()} selected={shownEvent()?.id === one().id} />}
            </Each>
            <If when={past().length && !found().length}>
              <NoMatch />
            </If>
            <If when={past().length}>
              <Text class="px-2.5 pt-3 text-xs text-muted-foreground">只留最近 200 条，退出后清空</Text>
            </If>
          </Rows>
        }
      >
        <Each of={shownRequest() ? [shownRequest()!] : []} key={(entry) => entry.id}>
          {(entry) => (
            <Detail title="等待批准">
              <Request entry={entry()} />
            </Detail>
          )}
        </Each>
        <Each of={shownEvent() ? [shownEvent()!] : []} key={(one) => one.id}>
          {(one) => <EventDetail event={one()} />}
        </Each>
      </Split>
    </If>
  );
}
