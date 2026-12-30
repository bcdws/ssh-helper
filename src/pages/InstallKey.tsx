// Puts a saved key into a `~/.ssh`, for git: shows what will be written, then asks for the master password.
import { effect, signal, Text, View } from "nsh";
import { call, codeOf, reason } from "../core/store";
import type { InstallPlan, Key } from "../core/types";
import { Button, Code, Dialog, Field, Notice, notify, Select } from "../ui";

export function InstallKey(props: { item: Key; onClose: () => void }) {
  const places = signal<{ value: string; title: string }[]>([]);
  const place = signal<string | null>(null);
  const file = signal(props.item.file ?? props.item.name.replace(/[^\w.-]+/g, "_"));
  const sites = signal(props.item.sites.join(" "));
  const plan = signal<InstallPlan | null>(null);
  const failure = signal<{ code: string; message: string } | null>(null);
  const password = signal("");
  const refused = signal(0);
  const busy = signal(false);
  const fail = (error: unknown) => failure.set({ code: codeOf(error), message: reason(error) });
  const failed = (...codes: string[]) => {
    const now = failure();
    return now && codes.includes(now.code) ? now.message : null;
  };

  call("key.places", {}).then((list) => {
    places.set(list.map(({ index, source }) => ({ value: String(index), title: source })));
    place.set(list.length ? "0" : null);
  }, fail);

  const order = () => ({ id: props.item.id, place: Number(place()), file: file().trim(), sites: sites() });
  let asked = 0;
  const look = async () => {
    const turn = ++asked;
    try {
      const next = await call("key.plan", order());
      if (turn !== asked) return;
      plan.set(next);
      failure.set(null);
    } catch (error) {
      if (turn !== asked) return;
      plan.set(null);
      fail(error);
    }
  };
  effect(() => {
    if (place() === null) return;
    // Read here, so that a change of either looks again.
    order();
    look();
  });

  const done = () => plan()?.installed && !plan()?.config;
  const install = async () => {
    const agreed = plan();
    if (busy() || !agreed || done()) return;
    if (!password()) return failure.set({ code: "need_password", message: "请输入主密码" });
    busy.set(true);
    try {
      await call("key.install", { ...order(), config: agreed.config, password: password() });
      const where = places().find((option) => option.value === place())?.title;
      props.onClose();
      notify("ok", `已安装到 ${where} 的 ~/.ssh/${file().trim()}`);
    } catch (error) {
      if (codeOf(error) === "changed") await look();
      if (codeOf(error) === "bad_password") refused.update((times) => times + 1);
      fail(error);
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={`安装 ${props.item.name} 到本机`}
      description="写到 ~/.ssh，给这台电脑上的 git 使用。写出去之后，本机的其他程序（包括 AI）也能读到它。"
      footer={
        <>
          <Button onPress={props.onClose}>{done() ? "关闭" : "取消"}</Button>
          <Button variant="primary" onPress={install} loading={busy()} disabled={!plan() || !!done()}>
            安装
          </Button>
        </>
      }
    >
      <View class="flex-row items-start gap-3">
        <Select class="min-w-0 flex-1" label="位置" options={places()} value={place()} onChange={place.set} error={failed("place")} />
        <Field class="min-w-0 flex-1" label="文件名" mono value={file()} onChange={file.set} error={failed("file")} />
      </View>
      <Field
        label="用于网站"
        value={sites()}
        onChange={sites.set}
        placeholder="github.com"
        help="多个用空格分开。留空就只放密钥，不改 SSH 配置"
        error={failed("sites")}
      />
      <If when={plan()?.config}>
        <View class="gap-1.5">
          <Text class="text-sm font-medium text-foreground">会加到 ~/.ssh/config 末尾</Text>
          <Code>{plan()?.config.trim() ?? ""}</Code>
          <Text class="text-xs text-muted-foreground">已有的配置会先备份。</Text>
        </View>
      </If>
      <If when={plan()?.kept.length}>
        <Notice tone="warning">
          <Text class="text-sm text-foreground">
            {`SSH 配置里已经有 ${plan()?.kept.join("、")}，用的是别的密钥，不会改动。要换成这把，请自己修改 IdentityFile。`}
          </Text>
        </Notice>
      </If>
      <If when={done()} else={
        <Field
          label="主密码"
          masked
          value={password()}
          onChange={password.set}
          error={failed("need_password", "bad_password")}
          refused={refused()}
          onSubmit={install}
        />
      }>
        <Text class="text-sm text-muted-foreground">这把密钥已经在那里了，不用再安装。</Text>
      </If>
      <If when={failed("", "gone", "changed", "install", "missing", "locked", "key_unreadable")}>
        <Text class="text-sm text-destructive">{failure()?.message}</Text>
      </If>
    </Dialog>
  );
}
