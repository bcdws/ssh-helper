import { signal, Text, View } from "nsh";
import { call, server, settings } from "../core/store";
import type { ApprovalMode } from "../core/types";
import { Button, Card, Code, confirm, CopyButton, Dot, Notice, notify, Page, Row, Section, Segments } from "../ui";
import { action } from "../ui/action";

type Kind = "claude" | "codex" | "json";

const KINDS: { value: Kind; title: string }[] = [
  { value: "claude", title: "Claude Code" },
  { value: "codex", title: "Codex" },
  { value: "json", title: "Cursor 等" },
];
const WHERE: Record<Kind, string> = {
  claude: "在终端里运行",
  codex: "加到 ~/.codex/config.toml",
  json: "加到客户端的 MCP 配置，例如 ~/.cursor/mcp.json",
};

const ASKS: Record<ApprovalMode, string> = {
  ask: "列出主机不询问，其余的先问你",
  password: "列出主机不询问，其余的要你输入主密码或 PIN",
  off: "现在都不询问，只有护栏会拦",
};

function config(kind: Kind, url: string, token: string): string {
  switch (kind) {
    case "claude":
      return `claude mcp add --scope user --transport http ssh ${url} --header "Authorization: Bearer ${token}"`;
    case "codex":
      return `[mcp_servers.ssh]\nurl = "${url}"\nhttp_headers = { Authorization = "Bearer ${token}" }`;
    case "json":
      return JSON.stringify({ mcpServers: { ssh: { type: "http", url, headers: { Authorization: `Bearer ${token}` } } } }, null, 2);
  }
}

const token = async () => (await call("token.get", {})).token;

export function Clients() {
  const kind = signal<Kind>("claude");
  const url = () => `http://127.0.0.1:${server()?.port}/mcp`;
  const connected = () => server()?.clients ?? [];
  const reset = action(async () => {
    const sure = await confirm({
      title: "更换访问令牌？",
      description: "已经配置好的客户端会立刻失效，要用新的配置重新添加。",
      action: "更换",
    });
    if (!sure) return;
    await call("token.reset", {});
    notify("ok", "已更换，请重新复制配置");
  });
  const retry = action(() => call("server.restart", {}));
  return (
    <Page title="客户端">
      <If when={server()?.error}>
        <Notice tone="destructive">
          <Text class="text-sm text-foreground">{`服务没有运行：${server()?.error}`}</Text>
          <Button size="sm" class="self-start" onPress={retry.start} loading={retry.busy()}>
            重试
          </Button>
        </Notice>
      </If>
      <Section title="连接状态">
        <Card>
          <Row title={server()?.running ? "正在运行" : "没有运行"} help="只接受这台电脑上的连接">
            <Text class="font-mono text-xs text-muted-foreground select-text">{url()}</Text>
            <CopyButton label="复制地址" text={url} />
          </Row>
          <Row title={connected().length ? "已连接的客户端" : "还没有客户端连接"} help={connected().length ? undefined : "把下面的配置加到 AI 客户端"}>
            <View class="shrink flex-row flex-wrap justify-end gap-x-4 gap-y-1">
              <Each of={connected()}>
                {(name) => (
                  <View class="flex-row items-center gap-2">
                    <Dot tone="success" />
                    <Text class="text-sm text-foreground">{name()}</Text>
                  </View>
                )}
              </Each>
            </View>
          </Row>
        </Card>
      </Section>
      <Section title="添加到客户端" help="复制的内容里带有访问令牌，不要发给别人">
        <View class="gap-3">
          <Segments label="客户端" options={KINDS} value={kind()} onChange={kind.set} />
          <Text class="text-sm text-muted-foreground">{WHERE[kind()]}</Text>
          <Code copy={async () => config(kind(), url(), await token())} label="复制配置">
            {config(kind(), url(), "••••••••")}
          </Code>
        </View>
      </Section>
      <Section title="AI 能用的工具" help={ASKS[settings()?.approval ?? "ask"]}>
        <Card>
          <Each of={server()?.tools ?? []}>
            {(tool) => (
              <Row title={tool().title} help={tool().description}>
                <Text class="font-mono text-xs text-muted-foreground select-text">{tool().name}</Text>
              </Row>
            )}
          </Each>
        </Card>
      </Section>
      <Card>
        <Row title="访问令牌" help="怀疑泄露时更换">
          <Button size="sm" onPress={reset.start} loading={reset.busy()}>
            更换…
          </Button>
        </Row>
      </Card>
    </Page>
  );
}
