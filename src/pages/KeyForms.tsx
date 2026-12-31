// Where a key comes from, and what it is called.
import { signal, Text, View } from "nsh";
import { files, fileName } from "../core/files";
import { call, codeOf, reason } from "../core/store";
import type { Key, NewKeyKind } from "../core/types";
import { Button, Choice, Dialog, Field, notify } from "../ui";
import { action } from "../ui/action";

const guess = (name: string) => ["github", "gitlab", "gitee"].filter((site) => name.toLowerCase().includes(site)).map((site) => `${site}.com`).join(" ");

export function ImportKey(props: { onDone: (id: string) => void; onClose: () => void }) {
  const name = signal("");
  const path = signal<string | null>(null);
  const text = signal("");
  const sites = signal("");
  const passphrase = signal("");
  const locked = signal(false);
  const failure = signal<string | null>(null);
  const pick = async () => {
    const chosen = await files.open({ title: "选择私钥" });
    if (!chosen) return;
    path.set(chosen);
    text.set("");
    failure.set(null);
    if (!name()) name.set(fileName(chosen));
    if (!sites()) sites.set(guess(fileName(chosen)));
  };
  const save = action(async () => {
    if (!path() && !text().trim()) return failure.set("请选择文件，或粘贴私钥内容");
    failure.set(null);
    const { id } = await call("key.import", {
      name: name().trim(),
      path: path() ?? undefined,
      text: path() ? undefined : text(),
      passphrase: passphrase() || undefined,
      sites: sites(),
    });
    props.onDone(id);
    props.onClose();
  }, (error) => {
    if (codeOf(error) === "key_needs_passphrase") locked.set(true);
    failure.set(reason(error));
  });
  return (
    <Dialog
      onClose={props.onClose}
      title="导入私钥"
      description="支持 OpenSSH、PEM 和 PuTTY 格式。加密保存后不再显示。"
      action="导入"
      onAction={save.start}
      busy={save.busy()}
      error={failure()}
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
        <Field label="私钥口令" masked autoFocus value={passphrase()} onChange={passphrase.set} onSubmit={save.start} />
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

export function GenerateKey(props: { onDone: (id: string) => void; onClose: () => void }) {
  const name = signal("");
  const kind = signal<NewKeyKind>("ed25519");
  const failure = signal<string | null>(null);
  const create = action(async () => {
    if (!name().trim()) return failure.set("请输入名称");
    const { id } = await call("key.generate", { name: name().trim(), kind: kind() });
    props.onDone(id);
    props.onClose();
    notify("ok", "已生成。把公钥加到服务器的 authorized_keys 后就能登录");
  });
  return (
    <Dialog
      onClose={props.onClose}
      title="生成密钥"
      description="私钥只保存在这里，公钥可以随时复制。"
      action="生成"
      onAction={create.start}
      busy={create.busy()}
    >
      <Field label="名称" value={name()} onChange={name.set} error={failure()} autoFocus onSubmit={create.start} />
      <Choice label="类型" options={KINDS} value={kind()} onChange={kind.set} />
    </Dialog>
  );
}

export function RenameKey(props: { item: Key; onClose: () => void }) {
  const { id } = props.item;
  const name = signal(props.item.name);
  const failure = signal<string | null>(null);
  const rename = action(async () => {
    if (!name().trim()) return failure.set("请输入名称");
    const { onClose } = props;
    await call("key.rename", { id, name: name().trim() });
    onClose();
  }, (error) => failure.set(reason(error)));
  return (
    <Dialog
      onClose={props.onClose}
      title="给密钥改名"
      description="只改这里显示的名称，不影响登录，也不改本机的密钥文件名。"
      action="保存"
      onAction={rename.start}
      busy={rename.busy()}
    >
      <Field label="名称" value={name()} onChange={name.set} error={failure()} autoFocus onSubmit={rename.start} />
    </Dialog>
  );
}
