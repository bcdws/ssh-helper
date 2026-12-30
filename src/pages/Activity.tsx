import { Text, View } from "nsh";
import { activity, call } from "../core/store";
import type { Activity as Event } from "../core/types";
import { Button, Card, Dot, Empty, Page } from "../ui";
import { action } from "../ui/action";

const STATE: Record<string, { text: string; tone: "muted" | "success" | "warning" | "destructive" }> = {
  waiting: { text: "等待批准", tone: "warning" },
  running: { text: "执行中", tone: "warning" },
  ok: { text: "完成", tone: "success" },
  failed: { text: "命令失败", tone: "destructive" },
  user_denied: { text: "已拒绝", tone: "muted" },
  approval_pending: { text: "没等到批准", tone: "muted" },
  policy_denied: { text: "被护栏拦下", tone: "destructive" },
  cancelled: { text: "已取消", tone: "muted" },
};
const stateOf = (event: Event) => STATE[event.state] ?? { text: "出错", tone: "destructive" as const };

const two = (value: number) => String(value).padStart(2, "0");
function time(at: number) {
  const date = new Date(at);
  return `${two(date.getHours())}:${two(date.getMinutes())}:${two(date.getSeconds())}`;
}
const took = (ms: number | null) => (ms === null ? "" : ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);

function EventRow(props: { event: Event }) {
  const state = () => stateOf(props.event);
  return (
    <View class="flex-row items-start gap-3 border-t border-border px-4 py-2.5 first:border-t-0">
      <Text class="w-16 pt-px text-xs text-muted-foreground tabular-nums">{time(props.event.at)}</Text>
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="line-clamp-2 font-mono text-xs text-foreground select-text">{props.event.text}</Text>
        <Text class="truncate text-xs text-muted-foreground">
          {[props.event.client, props.event.alias, props.event.detail].filter(Boolean).join(" · ")}
        </Text>
      </View>
      <View class="w-24 flex-row items-center gap-2">
        <Dot tone={state().tone} />
        <Text class="text-xs text-foreground">{state().text}</Text>
      </View>
      <Text class="w-14 text-right text-xs text-muted-foreground tabular-nums">{took(props.event.durationMs)}</Text>
    </View>
  );
}

export function Activity() {
  const clear = action(() => call("activity.clear", {}));
  return (
    <Page
      title="活动"
      detail="最近 200 条，只在内存里"
      actions={
        <If when={activity().length}>
          <Button onPress={clear.start} loading={clear.busy()}>
            清空
          </Button>
        </If>
      }
    >
      <If when={activity().length} else={
        <Empty icon="activity" title="还没有活动" help="AI 执行过的命令和传过的文件会列在这里，密码等敏感内容已遮住。" />
      }>
        <Card>
          <Each of={activity()} key={(event) => event.id}>
            {(event) => <EventRow event={event()} />}
          </Each>
        </Card>
      </If>
    </Page>
  );
}
