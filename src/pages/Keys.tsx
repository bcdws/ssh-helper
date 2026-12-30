import { signal, Text, View } from "nsh";
import { files, fileName } from "../core/files";
import { call, codeOf, keys, reason } from "../core/store";
import type { Key, NewKeyKind } from "../core/types";
import { Button, Card, Choice, confirm, CopyButton, Dialog, Empty, Field, IconButton, notify, Page } from "../ui";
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

const KINDS: { value: NewKeyKind; title: string; tag?: string; detail: string }[] = [
  { value: "ed25519", title: "Ed25519", tag: "推荐", detail: "安全、登录快、公钥很短。OpenSSH 6.5（2014 年）以后的系统和 GitHub 都支持。" },
  { value: "rsa4096", title: "RSA 4096", detail: "兼容性最好，老服务器、路由器和云平台都认。密钥长，生成要等几秒，登录稍慢。" },
  { value: "ecdsa256", title: "ECDSA P-256", detail: "又短又快，适合只接受 NIST 曲线的合规环境。没有这种要求就选 Ed25519。" },
  { value: "rsa2048", title: "RSA 2048", detail: "只给不接受更长 RSA 的老设备用。目前仍然安全，但余量最小。" },
];

function GenerateKey(props: { onClose: () => void }) {
  const name = signal("");
  const kind = signal<NewKeyKind>("ed25519");
  const failure = signal<string | null>(null);
  const create = action(async () => {
    if (!name().trim()) return failure.set("请输入名称");
    await call("key.generate", { name: name().trim(), kind: kind() });
    props.onClose();
    notify("ok", "已生成。把公钥加到服务器的 authorized_keys 后就能登录");
  });
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="生成密钥"
      description="私钥只保存在这里，公钥可以随时复制。"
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
      <Choice label="类型" options={KINDS} value={kind()} onChange={kind.set} />
    </Dialog>
  );
}

function RenameKey(props: { item: Key; onClose: () => void }) {
  const { id } = props.item;
  const name = signal(props.item.name);
  const failure = signal<string | null>(null);
  const rename = action(async () => {
    if (!name().trim()) return failure.set("请输入名称");
    const { onClose } = props;
    try {
      await call("key.rename", { id, name: name().trim() });
      onClose();
    } catch (error) {
      failure.set(reason(error));
    }
  });
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="给密钥改名"
      description="只改这里显示的名称，不影响登录，也不改本机的密钥文件名。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={rename.start} loading={rename.busy()}>
            保存
          </Button>
        </>
      }
    >
      <Field label="名称" value={name()} onChange={name.set} error={failure()} autoFocus onSubmit={rename.start} />
    </Dialog>
  );
}

function KeyRow(props: { item: Key }) {
  const used = () => props.item.usedBy;
  const users = () => [...used(), ...props.item.sites];
  const installing = signal(false);
  const renaming = signal(false);
  const remove = action(async () => {
    const { id, name } = props.item;
    const description = "私钥会从保险库里永久删除。本机 ~/.ssh 里的密钥文件和以前导出的备份不受影响。";
    if (await confirm({ title: `删除密钥 ${name}？`, description, action: "删除" })) await call("key.delete", { id });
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
      <IconButton icon="pencil" label={`给 ${props.item.name} 改名`} onPress={() => renaming.set(true)} />
      <IconButton
        icon="trash"
        label={used().length ? "使用中，不能删除" : `删除 ${props.item.name}`}
        disabled={used().length > 0}
        onPress={remove.start}
      />
      {installing() ? <InstallKey item={props.item} onClose={() => installing.set(false)} /> : null}
      {renaming() ? <RenameKey item={props.item} onClose={() => renaming.set(false)} /> : null}
    </View>
  );
}

export function Keys() {
  const open = signal<"import" | "generate" | null>(null);
  const close = () => open.set(null);
  const actions = () => (
    <>
      <Button onPress={() => open.set("generate")}>生成…</Button>
      <Button icon="plus" variant="primary" onPress={() => open.set("import")}>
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
