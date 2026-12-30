import { cleanup, createMotion, Scroll, signal, Text, View } from "nsh";
import { approvals, call, codeOf, reason, settings } from "../core/store";
import type { Approval } from "../core/types";
import { Button, Empty, Field, Notice, Page } from "../ui";
import { UnlockForm } from "./Gate";

/** Minutes the longer answer covers. */
const LONGER = 10;
/** A second press meant for the request before must not answer this one. */
const SETTLE = 600;

const VERB: Record<string, string> = { ssh_run: "执行命令", ssh_transfer: "传输文件", ssh_hosts: "查看主机列表" };

/** One request and its answer. Made anew for each request. */
export function Request(props: { entry: Approval }) {
  const { id, kind } = props.entry;
  const password = signal("");
  const error = signal<string | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  const settled = signal(false);
  const timer = setTimeout(() => settled.set(true), SETTLE);
  cleanup(() => clearTimeout(timer));
  const arriving = createMotion({ enter: { keyframes: { opacity: [0, 1], translateY: [8, 0] }, duration: 220, easing: "easeOut" } });
  const guarded = () => settings()?.approval === "password";

  const answer = async (approve: boolean, minutes = 0) => {
    if (busy() || !settled()) return;
    if (approve && guarded() && !password()) return error.set("请输入主密码");
    busy.set(true);
    try {
      await call("approval.answer", { id, approve, minutes, password: password() || undefined });
    } catch (failure) {
      if (codeOf(failure) === "gone") return;
      error.set(reason(failure));
      if (codeOf(failure) === "bad_password") refused.update((times) => times + 1);
    } finally {
      busy.set(false);
    }
  };

  return (
    <View class="min-h-0 shrink gap-3" style={arriving.style}>
      <View class="gap-0.5">
        <Text role="header" class="text-sm font-semibold text-foreground">
          {kind === "unlock"
            ? `${props.entry.client} 需要解锁才能继续`
            : `${props.entry.client} 要在 ${props.entry.alias} 上${VERB[props.entry.tool] ?? props.entry.tool}`}
        </Text>
        <If when={props.entry.note}>
          <Text class="text-xs text-muted-foreground">{props.entry.note}</Text>
        </If>
        <If when={!props.entry.waiting}>
          <Text class="text-xs text-muted-foreground">对方已停止等待。允许后，它在 10 分钟内重试同样的操作会直接执行。</Text>
        </If>
      </View>
      <If when={props.entry.text}>
        <Scroll class="max-h-60 min-h-0 shrink rounded-(--radius) border border-border bg-muted" contentClass="p-3">
          <Text class="font-mono text-sm text-foreground select-text">{props.entry.text}</Text>
        </Scroll>
      </If>
      <If when={props.entry.suspicious}>
        <Notice tone="warning">
          <Text class="text-sm text-foreground">里面有看不见或会打乱显示顺序的字符，已用 ⟨U+…⟩ 标出。确认清楚再允许。</Text>
        </Notice>
      </If>
      <If
        when={kind === "operation"}
        else={
          <View class="gap-2">
            <UnlockForm />
            <Button variant="ghost" onPress={() => answer(false)}>
              拒绝
            </Button>
          </View>
        }
      >
        <If when={guarded()}>
          <Field
            label="主密码"
            masked
            value={password()}
            onChange={(value) => {
              password.set(value);
              error.set(null);
            }}
            refused={refused()}
            onSubmit={() => answer(true)}
          />
        </If>
        <If when={error()}>
          <Text class="text-xs text-destructive">{error()}</Text>
        </If>
        <View class="flex-row justify-end gap-2">
          <Button onPress={() => answer(false)} disabled={!settled()}>
            拒绝
          </Button>
          <Button variant="outline" onPress={() => answer(true, LONGER)} disabled={!settled()}>
            {`${LONGER} 分钟内都允许`}
          </Button>
          <Button variant="primary" onPress={() => answer(true)} disabled={!settled()} loading={busy()}>
            允许
          </Button>
        </View>
      </If>
    </View>
  );
}

export function Approvals() {
  return (
    <Page title="审批" detail={approvals().length ? `${approvals().length} 个等待处理` : undefined}>
      <If when={approvals().length} else={
        <Empty icon="shield" title="没有等待处理的请求" help="AI 要执行命令或传文件时，会先弹窗问你，也会出现在这里。" />
      }>
        <Each of={approvals()} key={(entry) => entry.id}>
          {(entry) => (
            <View class="rounded-lg border border-border bg-card p-4">
              <Request entry={entry()} />
            </View>
          )}
        </Each>
      </If>
    </Page>
  );
}
