// The PIN: a few digits instead of the master password, until the app is started again.
import { signal, Text } from "nsh";
import { call, codeOf, pinDigits, pinSet, reason } from "../core/store";
import { Button, Dialog, Digits, Field, notify, Row, Segments } from "../ui";
import { action } from "../ui/action";
import { Labeled } from "../ui/Field";

const LENGTHS = [
  { value: "4", title: "4 位" },
  { value: "6", title: "6 位" },
] as const;

function SetPin(props: { onClose: () => void }) {
  const length = signal<"4" | "6">("6");
  const pin = signal("");
  const again = signal("");
  const password = signal("");
  const tried = signal(false);
  const failure = signal<{ code: string; message: string } | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  const short = () => (tried() && pin().length < Number(length()) ? `请输入 ${length()} 位数字` : null);
  const differs = signal<string | null>(null);
  const missing = () => (tried() && !password() ? "请输入主密码" : null);
  const save = async () => {
    tried.set(true);
    if (short() || busy()) return;
    if (again() !== pin()) {
      // Cells are typed again rather than corrected.
      again.set("");
      return differs.set("两次输入不一致");
    }
    if (missing()) return;
    busy.set(true);
    try {
      await call("vault.setPin", { password: password(), pin: pin() });
      props.onClose();
      notify("ok", "PIN 已设置");
    } catch (error) {
      if (codeOf(error) === "bad_password") refused.update((times) => times + 1);
      failure.set({ code: codeOf(error), message: reason(error) });
    } finally {
      busy.set(false);
    }
  };
  const wrong = () => (failure()?.code === "bad_password" ? failure()!.message : null);
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={pinSet() ? "更改 PIN" : "设置 PIN"}
      description="代替主密码解锁和批准操作。导出备份、安装密钥、放宽安全设置仍要主密码。"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            {pinSet() ? "更改" : "启用"}
          </Button>
        </>
      }
    >
      <Labeled label="长度">
        <Segments
          label="长度"
          options={LENGTHS}
          value={length()}
          onChange={(value) => {
            length.set(value);
            pin.set("");
            again.set("");
            differs.set(null);
            tried.set(false);
          }}
        />
      </Labeled>
      <Digits label="PIN" length={Number(length())} value={pin()} onChange={pin.set} error={short()} />
      <Digits label="再输入一次" length={Number(length())} value={again()} onChange={(value) => (again.set(value), differs.set(null))} error={differs()} />
      <Field
        label="主密码"
        masked
        value={password()}
        onChange={(value) => {
          password.set(value);
          failure.set(null);
        }}
        error={missing() ?? wrong()}
        refused={refused()}
        onSubmit={save}
      />
      <If when={failure() && !wrong()}>
        <Text class="text-sm text-destructive">{failure()?.message}</Text>
      </If>
    </Dialog>
  );
}

export function PinRow() {
  const setting = signal(false);
  const clear = action(() => call("vault.clearPin", {}));
  const help = () => {
    if (!pinSet()) return "用 4 位或 6 位数字代替主密码来解锁和批准";
    if (!pinDigits()) return "连续输错太多次，已停用。锁定后用主密码解锁就会恢复";
    return "重新打开应用后，第一次仍要输入主密码。连续输错 5 次会停用";
  };
  return (
    <>
      <Row title="PIN" help={help()}>
        <If when={pinSet()}>
          <Button size="sm" variant="ghost" onPress={clear.start} loading={clear.busy()}>
            关闭
          </Button>
        </If>
        <Button size="sm" variant="outline" onPress={() => setting.set(true)}>
          {pinSet() ? "更改…" : "设置…"}
        </Button>
      </Row>
      {setting() ? <SetPin onClose={() => setting.set(false)} /> : null}
    </>
  );
}
