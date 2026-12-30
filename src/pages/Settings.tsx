import { signal, View } from "nsh";
import { Application } from "nsh/desktop";
import { call, codeOf, pinDigits, reason, server, settings } from "../core/store";
import { span } from "../core/text";
import { check, checksItself, setChecksItself, update, updater, updateShown } from "../core/updates";
import type { ApprovalMode } from "../core/types";
import { Button, Card, Dialog, Field, notify, Page, Row, Section, Select, Switch } from "../ui";
import { action } from "../ui/action";
import { BackupSection } from "./Backup";
import { PinRow } from "./Pin";
import { createProof, ProofField } from "./Proof";

const approvals = (): { value: ApprovalMode; title: string }[] => [
  { value: "ask", title: "询问" },
  { value: "password", title: pinDigits() ? "询问并输入 PIN" : "询问并输入主密码" },
  { value: "off", title: "不询问" },
];
const approvalHelp = (mode: ApprovalMode, minutes: number) =>
  ({
    ask: `弹窗问你，可以只允许这次，或 ${span(minutes)}内都允许`,
    password: `同样弹窗问你，但要输入${pinDigits() ? " PIN 或" : ""}主密码才能允许`,
    off: "AI 可以直接操作所有没隐藏的主机，只有护栏会拦",
  })[mode];
const grantHelp = (minutes: number) => `弹窗里选“${span(minutes)}内都允许”后，同一个 AI 会话在同一台主机上不再问`;
const LOCK = [0, 15, 60, 240, 720].map((minutes) => ({ value: String(minutes), title: minutes === 0 ? "从不" : span(minutes) }));
const GRANT = [5, 10, 30, 60, 120, 240, 480].map((minutes) => ({ value: String(minutes), title: span(minutes) }));

type Change = { approval?: ApprovalMode; grantMinutes?: number };

/** Being asked less often takes the master password or the PIN first. */
function Loosen(props: { change: Change; onClose: () => void }) {
  const { approval, grantMinutes } = props.change;
  const minutes = grantMinutes ?? settings()?.grantMinutes ?? 10;
  const proof = createProof();
  const busy = signal(false);
  const save = async () => {
    if (busy()) return;
    const given = proof.read();
    if (!given) return;
    busy.set(true);
    try {
      await call("settings.save", { ...props.change, ...given });
      props.onClose();
    } catch (failure) {
      proof.refuse(failure);
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={`改为“${approval ? approvals().find((option) => option.value === approval)?.title : span(minutes)}”`}
      description={approval ? approvalHelp(approval, minutes) : grantHelp(minutes)}
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            更改
          </Button>
        </>
      }
    >
      <ProofField proof={proof} autoFocus onSubmit={save} />
    </Dialog>
  );
}

function ChangePassword(props: { onClose: () => void }) {
  const current = signal("");
  const next = signal("");
  const again = signal("");
  const tried = signal(false);
  const refused = signal<string | null>(null);
  const short = () => (tried() && [...next()].length < 8 ? "至少 8 个字符" : null);
  const differs = () => (tried() && again() !== next() ? "两次输入不一致" : null);
  const busy = signal(false);
  const save = async () => {
    tried.set(true);
    if (short() || differs() || busy()) return;
    busy.set(true);
    try {
      await call("vault.changePassword", { current: current(), next: next() });
      props.onClose();
      notify("ok", "主密码已更改");
    } catch (error) {
      refused.set(reason(error));
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title="更改主密码"
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            更改
          </Button>
        </>
      }
    >
      <Field label="当前主密码" masked autoFocus value={current()} onChange={current.set} error={refused()} />
      <Field label="新主密码" masked value={next()} onChange={next.set} error={short()} />
      <Field label="再输入一次" masked value={again()} onChange={again.set} error={differs()} onSubmit={save} />
    </Dialog>
  );
}

function PortRow() {
  const port = signal(String(server()?.port ?? ""));
  const changed = () => port() !== String(server()?.port ?? "");
  const save = action(async () => {
    const value = Number(port());
    if (!(value >= 1024 && value <= 65535)) throw new Error("端口要在 1024 到 65535 之间");
    await call("server.port", { port: value });
  });
  return (
    <Row title="端口" help="改了之后，要更新客户端里的地址" error={server()?.error}>
      <If when={changed()}>
        <Button size="sm" onPress={save.start} loading={save.busy()}>
          应用
        </Button>
      </If>
      <Field bare class="w-24" label="端口" mono digits value={port()} onChange={port.set} onSubmit={save.start} />
    </Row>
  );
}

function UpdateRows() {
  const looked = signal(false);
  const look = action(async () => {
    looked.set(false);
    if (await check()) updateShown.set(true);
    else looked.set(true);
  });
  const automatic = action(setChecksItself);
  const help = () => {
    const next = update();
    if (next) return `可以更新到 ${next.version}`;
    return looked() ? "已经是最新版本" : undefined;
  };
  return (
    <>
      <Row title={updater.version() ? `版本 ${updater.version()}` : "开发版本"} help={help()}>
        <If when={update()} else={
          <Button size="sm" onPress={look.start} loading={look.busy()}>
            检查更新
          </Button>
        }>
          <Button size="sm" onPress={() => updateShown.set(true)}>
            更新…
          </Button>
        </If>
      </Row>
      <Row title="自动检查更新" help="打开时和每天一次，向 GitHub 查询有没有新版本。只提醒，不会自己安装">
        <Switch label="自动检查更新" checked={checksItself()} onChange={automatic.start} />
      </Row>
    </>
  );
}

export function Settings() {
  const loosening = signal<Change | null>(null);
  const changing = signal(false);
  const atLogin = signal(false);
  const readLogin = () => Application.launchAtLogin().then(atLogin.set);
  readLogin();
  const login = action(async (on: boolean) => {
    atLogin.set(on);
    await Application.setLaunchAtLogin(on).finally(readLogin);
  });
  const save = async (change: Change) => {
    try {
      await call("settings.save", change);
    } catch (error) {
      if (codeOf(error) === "need_password") loosening.set(change);
      else notify("error", reason(error));
    }
  };
  const autoLock = action((minutes: string) => call("settings.save", { autoLockMinutes: Number(minutes) }));
  const mode = () => settings()?.approval ?? "ask";
  const minutes = () => settings()?.grantMinutes ?? 10;
  return (
    <>
      <Page title="设置">
        <Section title="安全">
          <Card>
            <Row title="AI 操作前" help={approvalHelp(mode(), minutes())}>
              <Select bare class="w-44" label="AI 操作前" options={approvals()} value={mode()} onChange={(value) => save({ approval: value as ApprovalMode })} />
            </Row>
            <If when={mode() !== "off"}>
              <Row title="不再询问的时长" help={`${grantHelp(minutes())}，锁定后作废`}>
                <Select
                  bare
                  class="w-44"
                  label="不再询问的时长"
                  options={GRANT}
                  value={String(minutes())}
                  onChange={(value) => save({ grantMinutes: Number(value) })}
                />
              </Row>
            </If>
            <Row title="自动锁定" help="没有操作多久之后锁定。锁定会断开所有连接">
              <Select bare class="w-44" label="自动锁定" options={LOCK} value={String(settings()?.autoLockMinutes ?? 0)} onChange={autoLock.start} />
            </Row>
            <Row title="主密码">
              <Button size="sm" onPress={() => changing.set(true)}>
                更改…
              </Button>
            </Row>
            <PinRow />
          </Card>
        </Section>
        <BackupSection />
        <Section title="应用">
          <Card>
            <Row title="登录 Windows 时启动">
              <Switch label="登录 Windows 时启动" checked={atLogin()} onChange={login.start} />
            </Row>
            <PortRow />
            <UpdateRows />
          </Card>
        </Section>
      </Page>
      {loosening() ? <Loosen change={loosening()!} onClose={() => loosening.set(null)} /> : null}
      {changing() ? <ChangePassword onClose={() => changing.set(false)} /> : null}
    </>
  );
}
