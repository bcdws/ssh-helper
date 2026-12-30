// The PIN: a few digits instead of the master password. Without a security chip, only until the app is started again.
import { signal, Text } from "nsh";
import { call, codeOf, hasChip, pinDigits, pinSet, reason } from "../core/store";
import { Button, Dialog, Digits, notify, Row, Segments } from "../ui";
import { action } from "../ui/action";
import { Labeled } from "../ui/Field";
import { createProof, ProofField } from "./Proof";

const LENGTHS = [
  { value: "4", title: "4 位" },
  { value: "6", title: "6 位" },
] as const;

const exceptions = () =>
  hasChip()
    ? "重新打开应用后也能用。导出备份和更改主密码仍要主密码。"
    : "导出备份和更改主密码仍要主密码。这台电脑没有可用的安全芯片（TPM），所以重新打开应用后的第一次也要。";

function SetPin(props: { onClose: () => void }) {
  const length = signal<"4" | "6">("6");
  const pin = signal("");
  const again = signal("");
  const proof = createProof();
  // Stays as it was when this opened, while the dialog fades.
  const another = pinSet();
  const tried = signal(false);
  const failure = signal<string | null>(null);
  const busy = signal(false);
  const short = () => (tried() && pin().length < Number(length()) ? `请输入 ${length()} 位数字` : null);
  const differs = signal<string | null>(null);
  const save = async () => {
    tried.set(true);
    failure.set(null);
    const given = proof.read();
    if (short() || busy()) return;
    if (again() !== pin()) {
      // Cells are typed again rather than corrected.
      again.set("");
      return differs.set("两次输入不一致");
    }
    if (!given) return;
    busy.set(true);
    try {
      await call("vault.setPin", { pin: pin(), ...("pin" in given ? { current: given.pin } : given) });
      props.onClose();
      notify("ok", another ? "PIN 已更改" : "PIN 已设置");
    } catch (error) {
      if (["bad_password", "bad_pin", "pin_off"].includes(codeOf(error))) proof.refuse(error);
      else failure.set(reason(error));
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={another ? "更改 PIN" : "设置 PIN"}
      description={`代替主密码解锁、批准操作和确认更改。${exceptions()}`}
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            {another ? "更改" : "启用"}
          </Button>
        </>
      }
    >
      {another ? <ProofField proof={proof} pinLabel="当前 PIN" autoFocus onSubmit={save} /> : null}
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
      <Digits label={another ? "新 PIN" : "PIN"} length={Number(length())} value={pin()} onChange={pin.set} error={short()} />
      <Digits label="再输入一次" length={Number(length())} value={again()} onChange={(value) => (again.set(value), differs.set(null))} error={differs()} />
      {another ? null : <ProofField proof={proof} onSubmit={save} />}
      <If when={failure()}>
        <Text class="text-sm text-destructive">{failure()}</Text>
      </If>
    </Dialog>
  );
}

export function PinRow() {
  const setting = signal(false);
  const clear = action(() => call("vault.clearPin", {}));
  const help = () => {
    if (!pinSet()) return "用 4 位或 6 位数字代替主密码";
    if (!pinDigits()) return "连续输错太多次，已停用。锁定后用主密码解锁就会恢复";
    return `${exceptions()}连续输错 5 次会停用`;
  };
  return (
    <>
      <Row title="PIN" help={help()}>
        <If when={pinSet()}>
          <Button size="sm" variant="ghost" onPress={clear.start} loading={clear.busy()}>
            关闭
          </Button>
        </If>
        <Button size="sm" onPress={() => setting.set(true)}>
          {pinSet() ? "更改…" : "设置…"}
        </Button>
      </Row>
      {setting() ? <SetPin onClose={() => setting.set(false)} /> : null}
    </>
  );
}
