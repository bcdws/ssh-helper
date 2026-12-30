import { signal, Text, View } from "nsh";
import { files, fileName } from "../core/files";
import { call, codeOf, keys, reason } from "../core/store";
import type { Key } from "../core/types";
import { Button, Card, confirm, CopyButton, Dialog, Empty, Field, IconButton, notify, Page } from "../ui";
import { action } from "../ui/action";
import { InstallKey } from "./InstallKey";

/** The git server a file name speaks of. */
const guess = (name: string) => ["github", "gitlab", "gitee"].filter((site) => name.toLowerCase().includes(site)).map((site) => `${site}.com`).join(" ");

function ImportKey(props: { onClose: () => void }) {
  const name = signal("");
  const path = signal<string | null>(null);
  const text = signal("");
  const sites = signal("");
  const passphrase = signal("");
  const locked = signal(false);
  const failure = signal<string | null>(null);
  const busy = signal(false);
  const pick = async () => {
    const chosen = await files.open({ title: "选择私钥" });
    if (!chosen) return;
    path.set(chosen);
    text.set("");
    failure.set(null);
    if (!name()) name.set(fileName(chosen));
    if (!sites()) sites.set(guess(fileName(chosen)));
  };
  const save = async () => {
    if (busy()) return;
    if (!path() && !text().trim()) return failure.set("请选择文件，或粘贴私钥内容");
    busy.set(true);
    failure.set(null);
    try {
      await call("key.import", {
        name: name().trim(),
        path: path() ?? undefined,
        text: path() ? undefined : text(),
        passphrase: passphrase() || undefined,
        sites: sites(),
      });
      props.onClose();
    } catch (error) {
      if (codeOf(error) === "key_needs_passphrase") locked.set(true);
      failure.set(reason(error));
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="导入私钥"
      description="支持 OpenSSH、PEM 和 PuTTY 格式。加密保存后不再显示。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            导入
          </Button>
        </>
      }
    >
      <View class="flex-row items-center gap-3">
        <Button onPress={pick}>选择文件…</Button>
        <Text class="min-w-0 flex-1 truncate text-sm text-muted-foreground">{path() ?? "或者在下面粘贴"}</Text>
      </View>
      <If when={!path()}>
        <Field label="私钥内容" multiline mono value={text()} onChange={text.set} placeholder="-----BEGIN OPENSSH PRIVATE KEY-----" />
      </If>
      <Field label="名称" value={name()} onChange={name.set} placeholder="可以留空" />
      <Field label="用于网站" value={sites()} onChange={sites.set} placeholder="github.com" help="只有 GitHub 这类代码网站的密钥才需要填" />
      <If when={locked()}>
        <Field label="私钥口令" masked autoFocus value={passphrase()} onChange={passphrase.set} onSubmit={save} />
      </If>
      <If when={failure()}>
        <Text class="text-sm text-destructive">{failure()}</Text>
      </If>
    </Dialog>
  );
}

function GenerateKey(props: { onClose: () => void }) {
  const name = signal("");
  const failure = signal<string | null>(null);
  const create = action(async () => {
    if (!name().trim()) return failure.set("请输入名称");
    await call("key.generate", { name: name().trim() });
    props.onClose();
    notify("ok", "已生成。把公钥加到服务器的 authorized_keys 后就能登录");
  });
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="生成密钥"
      description="生成一对 Ed25519 密钥，私钥只保存在这里。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={create.start} loading={create.busy()}>
            生成
          </Button>
        </>
      }
    >
      <Field label="名称" value={name()} onChange={name.set} error={failure()} autoFocus onSubmit={create.start} />
    </Dialog>
  );
}

function KeyRow(props: { item: Key }) {
  const used = () => props.item.usedBy;
  const users = () => [...used(), ...props.item.sites];
  const installing = signal(false);
  const remove = action(async () => {
    const { id, name } = props.item;
    const sure = await confirm({ title: `删除密钥 ${name}？`, description: "私钥会从这台电脑的保险库里永久删除。", action: "删除" });
    if (sure) await call("key.delete", { id });
  });
  return (
    <View class="flex-row items-center gap-3 border-t border-border px-4 py-3 first:border-t-0">
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="truncate text-sm font-medium text-foreground">{props.item.name}</Text>
        <Text class="truncate font-mono text-xs text-muted-foreground">{`${props.item.type} ${props.item.fingerprint}`}</Text>
        <Text class="truncate text-xs text-muted-foreground">{users().length ? `用于 ${users().join("、")}` : "没有主机使用"}</Text>
      </View>
      <CopyButton label="复制公钥" text={() => props.item.publicKey} />
      <IconButton icon="install" label="安装到本机…" onPress={() => installing.set(true)} />
      <IconButton
        icon="trash"
        label={used().length ? "使用中，不能删除" : `删除 ${props.item.name}`}
        disabled={used().length > 0}
        onPress={remove.start}
      />
      {installing() ? <InstallKey item={props.item} onClose={() => installing.set(false)} /> : null}
    </View>
  );
}

export function Keys() {
  const open = signal<"import" | "generate" | null>(null);
  const close = () => open.set(null);
  const actions = () => (
    <>
      <Button onPress={() => open.set("generate")}>生成…</Button>
      <Button icon="plus" variant={keys().length ? "secondary" : "primary"} onPress={() => open.set("import")}>
        导入…
      </Button>
    </>
  );
  return (
    <>
      <Page title="密钥" detail={keys().length ? `${keys().length} 个` : undefined} actions={<If when={keys().length}>{actions()}</If>}>
        <If when={keys().length} else={
          <Empty icon="key" title="还没有密钥" help="导入已有的私钥，或生成一对新的。从 SSH 配置导入主机时，会一起带上用到的私钥。">
            {actions()}
          </Empty>
        }>
          <Card>
            <Each of={keys()} key={(key) => key.id}>
              {(key) => <KeyRow item={key()} />}
            </Each>
          </Card>
        </If>
      </Page>
      {open() === "import" ? <ImportKey onClose={close} /> : null}
      {open() === "generate" ? <GenerateKey onClose={close} /> : null}
    </>
  );
}
