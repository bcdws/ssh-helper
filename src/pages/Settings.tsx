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

const approvals = (): { value: ApprovalMode; title: string }[] => [
  { value: "ask", title: "每次询问" },
  { value: "once", title: "询问一次" },
  { value: "password", title: pinDigits() ? "每次输入 PIN" : "每次输入主密码" },
  { value: "off", title: "不询问" },
];
const approvalHelp = (mode: ApprovalMode, minutes: number) =>
  ({
    ask: "AI 每次操作前都弹窗，点一下才执行",
    once: `允许一次后，同一个 AI 会话在同一台主机上 ${span(minutes)}内不再问`,
    password: `弹窗里要输入${pinDigits() ? " PIN 或" : ""}主密码才能允许`,
    off: "AI 可以直接操作所有没隐藏的主机，只有护栏会拦",
  })[mode];
const LOCK = [0, 15, 60, 240, 720].map((minutes) => ({ value: String(minutes), title: minutes === 0 ? "从不" : span(minutes) }));
const GRANT = [5, 10, 30, 60, 120, 240, 480].map((minutes) => ({ value: String(minutes), title: span(minutes) }));

type Change = { approval?: ApprovalMode; grantMinutes?: number };

/** Being asked less often takes the master password first. */
function Loosen(props: { change: Change; onClose: () => void }) {
  const { approval, grantMinutes } = props.change;
  const minutes = grantMinutes ?? settings()?.grantMinutes ?? 10;
  const password = signal("");
  const error = signal<string | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  const save = async () => {
    if (busy()) return;
    if (!password()) return error.set("请输入主密码");
    busy.set(true);
    try {
      await call("settings.save", { ...props.change, password: password() });
      props.onClose();
    } catch (failure) {
      error.set(reason(failure));
      if (codeOf(failure) === "bad_password") refused.update((times) => times + 1);
    } finally {
      busy.set(false);
    }
  };
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={`改为“${approval ? approvals().find((option) => option.value === approval)?.title : span(minutes)}”`}
      description={approvalHelp(approval ?? "once", minutes)}
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="primary" onPress={save} loading={busy()}>
            更改
          </Button>
        </>
      }
    >
      <Field label="主密码" masked autoFocus value={password()} onChange={password.set} error={error()} refused={refused()} onSubmit={save} />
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
        <Button size="sm" variant="outline" onPress={save.start} loading={save.busy()}>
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
          <Button size="sm" variant="outline" onPress={look.start} loading={look.busy()}>
            检查更新
          </Button>
        }>
          <Button size="sm" variant="outline" onPress={() => updateShown.set(true)}>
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
              <Row title="不再询问的时长" help={mode() === "once" ? "从允许的那一刻算起，锁定后作废" : `审批窗口里“${span(minutes())}内都允许”用的时间`}>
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
              <Button size="sm" variant="outline" onPress={() => changing.set(true)}>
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
