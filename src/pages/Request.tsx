// One request of the AI, with its answer: in the floating window, and under “活动”.
import { cleanup, createMotion, signal, Text, View } from "nsh";
import { call, codeOf, hosts, reason, settings } from "../core/store";
import { span } from "../core/text";
import type { Approval } from "../core/types";
import { Button, Code, type IconName, Notice, Tile } from "../ui";
import { action } from "../ui/action";
import { UnlockForm } from "./Gate";
import { createProof, ProofField } from "./Proof";

/** A second press meant for the request before must not answer this one. */
const SETTLE = 600;

export const VERB: Record<string, string> = { ssh_run: "执行命令", ssh_transfer: "传输文件", ssh_hosts: "查看主机列表", terminal: "终端" };

export const toolIcon = (tool: string): IconName => (tool === "ssh_transfer" ? "transfer" : "terminal");

/** One request and its answer. Made anew for each request. */
export function Request(props: { entry: Approval }) {
  const { id, kind } = props.entry;
  const proof = createProof();
  const error = signal<string | null>(null);
  const settled = signal(false);
  const timer = setTimeout(() => settled.set(true), SETTLE);
  cleanup(() => clearTimeout(timer));
  const arriving = createMotion({ enter: { keyframes: { opacity: [0, 1], translateY: [8, 0] }, duration: 220, easing: "easeOut" } });
  const guarded = () => settings()?.approval === "password";

  const host = () => hosts().find((one) => one.alias === props.entry.alias);
  const time = () => span(settings()?.grantMinutes ?? 10);

  const { busy, start: answer } = action(async (approve: boolean, remember?: boolean) => {
    if (!settled()) return;
    const given = approve && guarded() ? proof.read() : {};
    if (given) await call("approval.answer", { id, approve, remember: !!remember, ...given });
  }, (failure) => {
    if (codeOf(failure) === "gone") return;
    if (guarded()) proof.refuse(failure);
    else error.set(reason(failure));
  });

  return (
    <View class="min-h-0 shrink gap-4" style={arriving.style}>
      <View class="flex-row items-start gap-3.5">
        <Tile icon={kind === "unlock" ? "lock" : toolIcon(props.entry.tool)} tone="warning" size="lg" />
        <View class="min-w-0 flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">
            {kind === "unlock"
              ? `${props.entry.client} 需要解锁才能继续`
              : `${props.entry.client} 要在 ${props.entry.alias} 上${VERB[props.entry.tool] ?? props.entry.tool}`}
          </Text>
          <If when={kind === "operation" ? host() : undefined}>
            {(there) => (
              <Text class="text-xs text-muted-foreground">
                <Text class="font-mono">{`${there().user}@${there().host}:${there().port}`}</Text>
                {there().remark ? ` · ${there().remark}` : ""}
              </Text>
            )}
          </If>
          <If when={props.entry.note}>
            <Text class="text-xs text-muted-foreground">{props.entry.note}</Text>
          </If>
          <If when={!props.entry.waiting}>
            <Text class="text-xs text-muted-foreground">对方已停止等待。允许后，它在 10 分钟内重试同样的操作会直接执行。</Text>
          </If>
        </View>
      </View>
      <If when={props.entry.text}>
        <Code short command={props.entry.tool === "ssh_run"}>{props.entry.text}</Code>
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
          <ProofField proof={proof} onSubmit={() => answer(true)} />
        </If>
        <If when={error()}>
          <Text class="text-xs text-destructive">{error()}</Text>
        </If>
        <View class="flex-row items-center gap-2">
          <Button onPress={() => answer(false)} disabled={!settled()}>
            拒绝
          </Button>
          <View class="flex-1" />
          <Button onPress={() => answer(true, true)} disabled={!settled()}>
            {`${time()}内都允许`}
          </Button>
          <Button variant="primary" onPress={() => answer(true)} disabled={!settled()} loading={busy()}>
            允许这次
          </Button>
        </View>
        <Text class="text-end text-xs text-muted-foreground">{`“${time()}内都允许”只对这个会话在 ${props.entry.alias} 上有效`}</Text>
      </If>
    </View>
  );
}
