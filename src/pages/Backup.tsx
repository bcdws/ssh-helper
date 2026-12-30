// The encrypted backup: one file, opened with two keys made for it.
import { Clipboard, signal, Text, View } from "nsh";
import { files, fileName } from "../core/files";
import { call, codeOf, reason, vault } from "../core/store";
import { Button, Card, Dialog, Field, Notice, notify, Row, Section } from "../ui";
import { action } from "../ui/action";

/** Both keys as they are copied: one per line. */
const both = (first: string, second: string) => `${first.trim()}\n${second.trim()}`;

export function Restore(props: { onClose: () => void }) {
  const path = signal<string | null>(null);
  // Backups made before 0.3 open with the master password they were made with.
  const old = signal(false);
  const first = signal("");
  const second = signal("");
  const password = signal("");
  const failure = signal<{ code: string; message: string } | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  // Closing follows the state: the page under it changes with the vault.
  const replaces = vault() !== "missing";
  const fail = (error: unknown) => failure.set({ code: codeOf(error), message: reason(error) });
  const pick = async () => {
    const chosen = await files.open({ title: "选择备份文件" });
    if (!chosen) return;
    path.set(null);
    failure.set(null);
    try {
      old.set(!(await call("backup.look", { path: chosen })).keys);
      path.set(chosen);
    } catch (error) {
      fail(error);
    }
  };
  const paste = action(async () => {
    const parts = (await Clipboard.readText()).split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
    if (parts.length !== 2) throw new Error("剪贴板里不是两段密钥。它们应该各占一行");
    first.set(parts[0]);
    second.set(parts[1]);
    failure.set(null);
  });
  const restore = async () => {
    if (busy()) return;
    const from = path();
    if (!from) return failure.set({ code: "", message: "请选择备份文件" });
    if (old() ? !password() : !first().trim() || !second().trim()) {
      return failure.set(old() ? { code: "bad_password", message: "请输入主密码" } : { code: "bad_backup_keys", message: "请填写两段密钥" });
    }
    busy.set(true);
    try {
      const opener = old() ? { password: password() } : { first: first(), second: second() };
      const { kept } = await call("backup.restore", { path: from, ...opener });
      props.onClose();
      notify("ok", kept ? `已恢复。原来的内容另存为 ${kept}` : "已恢复");
    } catch (error) {
      if (["bad_password", "bad_backup_keys"].includes(codeOf(error))) refused.update((times) => times + 1);
      fail(error);
    } finally {
      busy.set(false);
    }
  };
  const said = (code: string) => (failure()?.code === code ? failure()!.message : null);
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="从备份恢复"
      description="恢复主机、密钥和安全设置。主密码和 PIN 也变成备份里的，以后用它们解锁。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={restore} loading={busy()}>
            恢复
          </Button>
        </>
      }
    >
      <If when={replaces}>
        <Notice tone="warning">
          <Text class="text-sm text-foreground">现在的主机、密钥和设置会被全部替换，原来的内容在数据文件夹里另存一份。</Text>
        </Notice>
      </If>
      <View class="flex-row items-center gap-3">
        <Button onPress={pick}>选择文件…</Button>
        <Text class="min-w-0 flex-1 truncate text-sm text-muted-foreground">{path() ? fileName(path()!) : "还没有选择"}</Text>
      </View>
      <If when={old()} else={
        <>
          <Field label="第一段密钥" mono value={first()} onChange={first.set} onSubmit={restore} />
          <Field
            label="第二段密钥"
            mono
            value={second()}
            onChange={second.set}
            error={said("bad_backup_keys")}
            refused={refused()}
            onSubmit={restore}
          />
          <Button size="sm" variant="outline" class="self-start" onPress={paste.start}>
            粘贴两段
          </Button>
        </>
      }>
        <Field
          label="备份的主密码"
          help="这是旧版本导出的备份，用当时的主密码打开"
          masked
          value={password()}
          onChange={password.set}
          error={said("bad_password")}
          refused={refused()}
          onSubmit={restore}
        />
      </If>
      <If when={failure() && !said("bad_password") && !said("bad_backup_keys")}>
        <Text class="text-sm text-destructive">{failure()?.message}</Text>
      </If>
    </Dialog>
  );
}

function Export(props: { onClose: () => void }) {
  const first = signal("");
  const second = signal("");
  const password = signal("");
  const saved = signal<string | null>(null);
  const failure = signal<{ code: string; message: string } | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  const copied = signal(false);
  const fail = (error: unknown) => failure.set({ code: codeOf(error), message: reason(error) });
  const generate = async () => {
    try {
      const made = await call("backup.keys", {});
      first.set(made.first);
      second.set(made.second);
      copied.set(false);
      failure.set(null);
    } catch (error) {
      fail(error);
    }
  };
  generate();
  const edit = (part: typeof first) => (value: string) => {
    part.set(value);
    copied.set(false);
  };
  const copy = async () => {
    await Clipboard.writeText(both(first(), second()));
    copied.set(true);
  };
  const save = async () => {
    if (busy()) return;
    if ([first(), second()].some((part) => [...part.trim()].length < 8) || first().trim() === second().trim()) {
      return failure.set({ code: "weak_backup_keys", message: "每段至少 8 个字符，两段不能相同" });
    }
    if (!password()) return failure.set({ code: "bad_password", message: "请输入主密码" });
    busy.set(true);
    try {
      const day = new Date();
      const date = [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((part) => String(part).padStart(2, "0")).join("");
      const path = await files.save({ title: "导出备份", fileName: `SSH-Helper-${date}.backup` });
      if (!path) return;
      await call("backup.save", { path, first: first(), second: second(), password: password() });
      failure.set(null);
      saved.set(fileName(path));
    } catch (error) {
      if (codeOf(error) === "bad_password") refused.update((times) => times + 1);
      fail(error);
    } finally {
      busy.set(false);
    }
  };
  const said = (code: string) => (failure()?.code === code ? failure()!.message : null);
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={saved() ? "已导出" : "导出备份"}
      description={
        saved()
          ? `${saved()} 只能用下面两段密钥打开。关闭后不再显示。`
          : "恢复时两段密钥都要填，缺一段就打不开。最好分开保存，也不要和备份文件放在一起。"
      }
      footer={
        <If when={saved()} else={
          <>
            <Button onPress={props.onClose}>取消</Button>
            <Button variant="primary" onPress={save} loading={busy()}>
              导出…
            </Button>
          </>
        }>
          <Button variant="primary" onPress={props.onClose}>
            完成
          </Button>
        </If>
      }
    >
      <Field label="第一段密钥" mono readOnly={!!saved()} value={first()} onChange={edit(first)} />
      <Field label="第二段密钥" mono readOnly={!!saved()} value={second()} onChange={edit(second)} error={said("weak_backup_keys")} />
      <View class="flex-row gap-2">
        <Button size="sm" variant="outline" icon={copied() ? "check" : "copy"} onPress={copy}>
          {copied() ? "已复制两段" : "复制两段"}
        </Button>
        <If when={!saved()}>
          <Button size="sm" variant="ghost" onPress={generate}>
            重新生成
          </Button>
        </If>
      </View>
      <If when={!saved()}>
        <Field
          label="主密码"
          help="备份里有全部私钥，所以要确认是你本人"
          masked
          value={password()}
          onChange={password.set}
          error={said("bad_password")}
          refused={refused()}
          onSubmit={save}
        />
      </If>
      <If when={failure() && !said("bad_password") && !said("weak_backup_keys")}>
        <Text class="text-sm text-destructive">{failure()?.message}</Text>
      </If>
    </Dialog>
  );
}

export function BackupSection() {
  const open = signal<"export" | "restore" | null>(null);
  const close = () => open.set(null);
  return (
    <>
      <Section title="备份">
        <Card>
          <Row title="导出备份" help="一个加密文件，用单独的两段密钥打开。换电脑时用它恢复">
            <Button size="sm" variant="outline" onPress={() => open.set("export")}>
              导出…
            </Button>
          </Row>
          <Row title="从备份恢复" help="替换现在的主机、密钥和安全设置">
            <Button size="sm" variant="outline" onPress={() => open.set("restore")}>
              恢复…
            </Button>
          </Row>
        </Card>
      </Section>
      {open() === "export" ? <Export onClose={close} /> : null}
      {open() === "restore" ? <Restore onClose={close} /> : null}
    </>
  );
}
