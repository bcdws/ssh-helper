// The encrypted backup: one file, opened with the master password it was made with.
import { signal, Text, View } from "nsh";
import { files, fileName } from "../core/files";
import { call, codeOf, reason, vault } from "../core/store";
import { Button, Card, Dialog, Field, Notice, notify, Row, Section } from "../ui";
import { action } from "../ui/action";

export function Restore(props: { onClose: () => void }) {
  const path = signal<string | null>(null);
  const password = signal("");
  const failure = signal<{ code: string; message: string } | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  // Closing follows the state: the page under it changes with the vault.
  const replaces = vault() !== "missing";
  const pick = async () => {
    const chosen = await files.open({ title: "选择备份文件" });
    if (!chosen) return;
    path.set(chosen);
    failure.set(null);
  };
  const restore = async () => {
    if (busy()) return;
    const from = path();
    if (!from) return failure.set({ code: "", message: "请选择备份文件" });
    if (!password()) return failure.set({ code: "bad_password", message: "请输入主密码" });
    busy.set(true);
    try {
      const { kept } = await call("backup.restore", { path: from, password: password() });
      props.onClose();
      notify("ok", kept ? `已恢复。原来的内容另存为 ${kept}` : "已恢复");
    } catch (error) {
      if (codeOf(error) === "bad_password") refused.update((times) => times + 1);
      failure.set({ code: codeOf(error), message: reason(error) });
    } finally {
      busy.set(false);
    }
  };
  const wrong = () => failure()?.code === "bad_password";
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="从备份恢复"
      description="恢复主机、密钥和安全设置。之后用备份的主密码解锁。"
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
      <Field
        label="备份的主密码"
        masked
        value={password()}
        onChange={password.set}
        error={wrong() ? failure()?.message : null}
        refused={refused()}
        onSubmit={restore}
      />
      <If when={failure() && !wrong()}>
        <Text class="text-sm text-destructive">{failure()?.message}</Text>
      </If>
    </Dialog>
  );
}

export function BackupSection() {
  const restoring = signal(false);
  const save = action(async () => {
    const day = new Date();
    const date = [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((part) => String(part).padStart(2, "0")).join("");
    const path = await files.save({ title: "导出备份", fileName: `SSH-Helper-${date}.backup` });
    if (!path) return;
    await call("backup.save", { path });
    notify("ok", `已导出 ${fileName(path)}`);
  });
  return (
    <>
      <Section title="备份">
        <Card>
          <Row title="导出备份" help="一个加密文件，用现在的主密码才能打开。换电脑时用它恢复">
            <Button size="sm" variant="outline" onPress={save.start} loading={save.busy()}>
              导出…
            </Button>
          </Row>
          <Row title="从备份恢复" help="替换现在的主机、密钥和安全设置">
            <Button size="sm" variant="outline" onPress={() => restoring.set(true)}>
              恢复…
            </Button>
          </Row>
        </Card>
      </Section>
      {restoring() ? <Restore onClose={() => restoring.set(false)} /> : null}
    </>
  );
}
