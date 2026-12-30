import { signal, View } from "nsh";
import { Application } from "nsh/desktop";
import { call, codeOf, reason, server, settings } from "../core/store";
import type { ApprovalMode } from "../core/types";
import { Button, Card, Dialog, Field, notify, Page, Row, Section, Select, Switch } from "../ui";
import { action } from "../ui/action";
import { BackupSection } from "./Backup";

const APPROVAL: { value: ApprovalMode; title: string }[] = [
  { value: "ask", title: "每次询问" },
  { value: "password", title: "每次输入主密码" },
  { value: "off", title: "不询问" },
];
const APPROVAL_HELP: Record<ApprovalMode, string> = {
  ask: "AI 每次操作前都弹窗，点一下才执行",
  password: "弹窗里要输入主密码才能允许",
  off: "AI 可以直接操作所有没隐藏的主机，只有护栏会拦",
};
const LOCK = [0, 15, 60, 240, 720].map((minutes) => ({
  value: String(minutes),
  title: minutes === 0 ? "从不" : minutes < 60 ? `${minutes} 分钟` : `${minutes / 60} 小时`,
}));

/** Loosening the approval asks for the master password first. */
function Loosen(props: { mode: ApprovalMode; onClose: () => void }) {
  const password = signal("");
  const error = signal<string | null>(null);
  const refused = signal(0);
  const busy = signal(false);
  const save = async () => {
    if (busy()) return;
    if (!password()) return error.set("请输入主密码");
    busy.set(true);
    try {
      await call("settings.save", { approval: props.mode, password: password() });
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
      title={`改为“${APPROVAL.find((option) => option.value === props.mode)?.title}”`}
      description={APPROVAL_HELP[props.mode]}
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

export function Settings() {
  const loosening = signal<ApprovalMode | null>(null);
  const changing = signal(false);
  const atLogin = signal(false);
  const readLogin = () => Application.launchAtLogin().then(atLogin.set);
  readLogin();
  const login = action(async (on: boolean) => {
    atLogin.set(on);
    await Application.setLaunchAtLogin(on).finally(readLogin);
  });
  const approve = async (mode: ApprovalMode) => {
    try {
      await call("settings.save", { approval: mode });
    } catch (error) {
      if (codeOf(error) === "need_password") loosening.set(mode);
      else notify("error", reason(error));
    }
  };
  const autoLock = action((minutes: string) => call("settings.save", { autoLockMinutes: Number(minutes) }));
  const mode = () => settings()?.approval ?? "ask";
  return (
    <>
      <Page title="设置">
        <Section title="安全">
          <Card>
            <Row title="AI 操作前" help={APPROVAL_HELP[mode()]}>
              <Select bare class="w-44" label="AI 操作前" options={APPROVAL} value={mode()} onChange={(value) => approve(value as ApprovalMode)} />
            </Row>
            <Row title="自动锁定" help="没有操作多久之后锁定。锁定会断开所有连接">
              <Select bare class="w-44" label="自动锁定" options={LOCK} value={String(settings()?.autoLockMinutes ?? 0)} onChange={autoLock.start} />
            </Row>
            <Row title="主密码">
              <Button size="sm" variant="outline" onPress={() => changing.set(true)}>
                更改…
              </Button>
            </Row>
          </Card>
        </Section>
        <BackupSection />
        <Section title="应用">
          <Card>
            <Row title="登录 Windows 时启动">
              <Switch label="登录 Windows 时启动" checked={atLogin()} onChange={login.start} />
            </Row>
            <PortRow />
          </Card>
        </Section>
      </Page>
      {loosening() ? <Loosen mode={loosening()!} onClose={() => loosening.set(null)} /> : null}
      {changing() ? <ChangePassword onClose={() => changing.set(false)} /> : null}
    </>
  );
}
