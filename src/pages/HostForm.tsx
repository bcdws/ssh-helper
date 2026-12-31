import { signal, View } from "nsh";
import { call, hosts, keys, reason } from "../core/store";
import type { AuthKind, Host } from "../core/types";
import { sshTarget } from "../core/text";
import { Button, Checkbox, Dialog, Field, Select, Segments } from "../ui";
import { action } from "../ui/action";
import { Labeled } from "../ui/Field";
import { ImportKey } from "./KeyForms";

const AUTH: { value: AuthKind; title: string }[] = [
  { value: "key", title: "密钥" },
  { value: "password", title: "密码" },
  { value: "agent", title: "ssh-agent" },
];
const DIRECT = "";

/** Adds a host, or changes `host`. Made anew each time it opens. */
export function HostForm(props: { host: Host | null; onSaved: (id: string, isNew: boolean) => void; onClose: () => void }) {
  const host = props.host;
  const alias = signal(host?.alias ?? "");
  const address = signal(host?.host ?? "");
  const port = signal(String(host?.port ?? 22));
  const user = signal(host?.user ?? "root");
  const auth = signal<AuthKind>(host?.auth ?? "key");
  const keyId = signal<string | null>(host?.keyId ?? (keys().length === 1 ? keys()[0].id : null));
  const password = signal("");
  const jumpId = signal(host?.jumpId ?? DIRECT);
  const remark = signal(host?.remark ?? "");
  const hidden = signal(host?.hidden ?? false);
  const bringing = signal(false);
  const tried = signal(false);
  const failure = signal<string | null>(null);

  const missing = (value: string, text: string) => (tried() && !value.trim() ? text : null);
  const badPort = () => (tried() && !(Number(port()) >= 1 && Number(port()) <= 65535) ? "1 到 65535" : null);
  const badKey = () => (tried() && auth() === "key" && !keyId() ? (keys().length ? "请选择密钥" : "请先导入私钥") : null);
  const badPassword = () => (tried() && auth() === "password" && !password() && !host?.hasPassword ? "请输入登录密码" : null);
  const jumps = () => [
    { value: DIRECT, title: "直接连接" },
    ...hosts().filter((other) => other.id !== host?.id).map((other) => ({ value: other.id, title: other.alias })),
  ];

  /** `user@host:port` or an ssh command, pasted into the address, fills the fields it speaks of. */
  const spread = () => {
    const target = sshTarget(address());
    if (!target) return;
    address.set(target.host);
    if (target.user) user.set(target.user);
    if (target.port) port.set(String(target.port));
  };

  const save = action(async () => {
    spread();
    tried.set(true);
    if (!alias().trim() || !address().trim() || !user().trim() || badPort() || badKey() || badPassword()) return;
    failure.set(null);
    const { id } = await call("host.save", {
      id: host?.id,
      alias: alias().trim(),
      host: address().trim(),
      port: Number(port()),
      user: user().trim(),
      auth: auth(),
      keyId: auth() === "key" ? keyId() : null,
      jumpId: jumpId() || null,
      remark: remark().trim(),
      hidden: hidden(),
      password: auth() === "password" && password() ? password() : undefined,
    });
    props.onSaved(id, !host);
    props.onClose();
  }, (error) => failure.set(reason(error)));

  return (
    <Dialog
      onClose={props.onClose}
      title={host ? `编辑 ${host.alias}` : "添加主机"}
      action="保存"
      onAction={save.start}
      busy={save.busy()}
    >
      <Field
        label="别名"
        help="AI 用这个名字称呼它"
        placeholder="web-1"
        value={alias()}
        onChange={alias.set}
        error={missing(alias(), "请输入别名") ?? failure()}
      />
      <View class="flex-row items-start gap-3">
        <Field
          class="flex-1"
          label="地址"
          help="可以直接粘贴 user@host:port 或 ssh 命令"
          mono
          placeholder="192.0.2.10"
          value={address()}
          onChange={address.set}
          onBlur={spread}
          error={missing(address(), "请输入地址")}
        />
        <Field class="w-24" label="端口" mono digits value={port()} onChange={port.set} error={badPort()} />
      </View>
      <View class="flex-row items-start gap-3">
        <Field class="flex-1" label="用户名" mono value={user()} onChange={user.set} error={missing(user(), "请输入用户名")} />
        <Select class="flex-1" label="跳板机" options={jumps()} value={jumpId()} onChange={jumpId.set} />
      </View>
      <Labeled label="登录方式" help={auth() === "agent" ? "使用本机正在运行的 ssh-agent 里的密钥" : undefined}>
        <Segments label="登录方式" options={AUTH} value={auth()} onChange={auth.set} />
      </Labeled>
      <If when={auth() === "key"}>
        <Labeled label="私钥" error={badKey()}>
          <View class="flex-row items-center gap-2">
            <Select
              bare
              class="min-w-0 flex-1"
              label="私钥"
              options={keys().map((key) => ({ value: key.id, title: key.name }))}
              value={keyId()}
              onChange={keyId.set}
              placeholder={keys().length ? "选择密钥" : "还没有密钥"}
              error={badKey()}
            />
            <Button onPress={() => bringing.set(true)}>导入…</Button>
          </View>
        </Labeled>
      </If>
      <If when={auth() === "password"}>
        <Field
          label="登录密码"
          masked
          value={password()}
          onChange={password.set}
          help={host?.hasPassword ? "已保存，留空则不修改" : undefined}
          error={badPassword()}
        />
      </If>
      <Field label="备注" help="会和主机一起告诉 AI" placeholder="生产环境，改配置前先备份" value={remark()} onChange={remark.set} />
      <Checkbox label="对 AI 可见" detail="不勾选就不出现在 AI 的主机列表里，也不能使用；仍可当跳板机" checked={!hidden()} onChange={(on) => hidden.set(!on)} />
      {bringing() ? <ImportKey onDone={keyId.set} onClose={() => bringing.set(false)} /> : null}
    </Dialog>
  );
}
