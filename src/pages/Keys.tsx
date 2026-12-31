import { computed, signal, Text, View } from "nsh";
import { call, hosts, keys } from "../core/store";
import { day, keyKind } from "../core/text";
import type { Key } from "../core/types";
import { chosen, matching, searched, show } from "../core/view";
import {
  type Action, AddMenu, Button, Card, Code, confirm, CopyButton, Detail, Empty, Fact, keyLabel, Link, ListRow, MoreMenu, NoMatch, Pill, Rows,
  Section, shortcut, Split, Tile, Value,
} from "../ui";
import { action } from "../ui/action";
import { InstallKey } from "./InstallKey";
import { GenerateKey, ImportKey, RenameKey } from "./KeyForms";

type Open = { form: "import" | "generate" } | { form: "rename" | "install"; item: Key };

const users = (key: Key) => [...key.usedBy, ...key.sites];

function KeyDetail(props: { item: Key; actions: Action[]; onInstall: () => void }) {
  return (
    <Detail
      title={props.item.name}
      icon="key"
      status={<Pill>{keyKind(props.item.type)}</Pill>}
      under={<Text class="truncate text-sm text-muted-foreground">{`${day(props.item.createdAt * 1000)} 添加`}</Text>}
    >
      <View class="flex-row items-center gap-2">
        <Button icon="install" onPress={props.onInstall}>
          安装到本机…
        </Button>
        <MoreMenu label={`${props.item.name} 的更多操作`} actions={props.actions} />
      </View>
      <Section title="公钥" help="加到服务器的 ~/.ssh/authorized_keys，或代码网站的 SSH 密钥设置里。私钥不会显示">
        <Code copy={() => props.item.publicKey} label="复制公钥">
          {props.item.publicKey}
        </Code>
      </Section>
      <Section title="用在哪里" help={props.item.usedBy.length ? "有主机在用时不能删除" : undefined}>
        <Card>
          <Fact label="主机">
            <Each of={props.item.usedBy}>
              {(alias) => <Link onPress={() => show("hosts", hosts().find((host) => host.alias === alias())?.id)}>{alias()}</Link>}
            </Each>
            <If when={!props.item.usedBy.length}>
              <Value>没有主机使用</Value>
            </If>
          </Fact>
          <If when={props.item.sites.length}>
            <Fact label="代码网站">
              <Value>{props.item.sites.join("、")}</Value>
            </Fact>
          </If>
        </Card>
      </Section>
      <Section title="详情">
        <Card>
          <Fact label="指纹">
            <Value mono>{props.item.fingerprint}</Value>
            <CopyButton label="复制指纹" text={() => props.item.fingerprint} />
          </Fact>
        </Card>
      </Section>
    </Detail>
  );
}

export function Keys() {
  const open = signal<Open | null>(null);
  const close = () => open.set(null);
  const added = (id: string) => show("keys", id);
  const bring = () => open.set({ form: "import" });
  const make = () => open.set({ form: "generate" });
  shortcut("mod+n", bring);
  const found = computed(() => matching(keys(), searched.keys(), (key) => [key.name, keyKind(key.type), key.fingerprint, ...users(key)]));
  const current = computed(() => found().find((key) => key.id === chosen.keys()) ?? found()[0]);
  const remove = action(async ({ id, name }: Key) => {
    const description = "私钥会从保险库里永久删除。本机 ~/.ssh 里的密钥文件和以前导出的备份不受影响。";
    if (await confirm({ title: `删除密钥 ${name}？`, description, action: "删除" })) await call("key.delete", { id });
  });
  const actions = (item: Key): Action[] => [
    { label: "改名…", icon: "pencil", onSelect: () => open.set({ form: "rename", item }) },
    { label: "删除…", icon: "trash", onSelect: () => void remove.start(item), destructive: true, disabled: item.usedBy.length > 0 },
  ];
  const install = (item: Key) => open.set({ form: "install", item });
  return (
    <>
      <If
        when={keys().length}
        else={
          <Detail title="密钥" bare>
            <Empty icon="key" title="还没有密钥" help="导入已有的私钥，或生成一对新的。从 SSH 配置导入主机时，会一起带上用到的私钥。">
              <Button icon="download" variant="primary" onPress={bring}>
                导入私钥…
              </Button>
              <Button icon="plus" onPress={make}>
                生成新密钥…
              </Button>
            </Empty>
          </Detail>
        }
      >
        <Split
          title="密钥"
          count={keys().length}
          action={
            <AddMenu
              label="添加密钥"
              actions={[
                { label: "导入私钥…", icon: "download", keys: keyLabel("mod+n"), onSelect: bring },
                { label: "生成新密钥…", icon: "plus", onSelect: make },
              ]}
            />
          }
          search={searched.keys()}
          onSearch={searched.keys.set}
          searchLabel="搜索密钥"
          list={
            <If when={found().length} else={<NoMatch />}>
              <Rows label="密钥">
                <Each of={found()} key={(key) => key.id}>
                  {(key) => (
                    <ListRow
                      name={key().name}
                      about={keyKind(key().type)}
                      selected={current()?.id === key().id}
                      onPress={() => chosen.keys.set(key().id)}
                      actions={[{ label: "安装到本机…", icon: "install", onSelect: () => install(key()) }, ...actions(key())]}
                    >
                      <Tile icon="key" />
                      <View class="min-w-0 flex-1 gap-0.5">
                        <Text class="truncate text-sm font-medium text-foreground">{key().name}</Text>
                        <Text class="truncate text-xs text-muted-foreground">
                          {`${keyKind(key().type)} · ${users(key()).length ? `用于 ${users(key()).join("、")}` : "没有主机使用"}`}
                        </Text>
                      </View>
                    </ListRow>
                  )}
                </Each>
              </Rows>
            </If>
          }
        >
          <Each of={current() ? [current()!] : []} key={(key) => key.id}>
            {(key) => <KeyDetail item={key()} actions={actions(key())} onInstall={() => install(key())} />}
          </Each>
        </Split>
      </If>
      {(() => {
        const now = open();
        switch (now?.form) {
          case "import":
            return <ImportKey onDone={added} onClose={close} />;
          case "generate":
            return <GenerateKey onDone={added} onClose={close} />;
          case "rename":
            return <RenameKey item={now.item} onClose={close} />;
          case "install":
            return <InstallKey item={now.item} onClose={close} />;
          default:
            return null;
        }
      })()}
    </>
  );
}
