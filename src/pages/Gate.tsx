// The whole window while the vault is not open: first setup, unlock, or what went wrong.
import type { JSX } from "nsh";
import { signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { call, coreFault, coreState, reason, restart, vault } from "../core/store";
import { Button, Field, Icon, SchemeButton, Spinner } from "../ui";
import { action } from "../ui/action";
import { installing } from "../core/updates";
import { Restore } from "./Backup";
import { createProof, ProofField } from "./Proof";

function Panel(props: { title: string; help: string; children: JSX.Element }) {
  return (
    <View class="w-80 gap-5">
      <View class="gap-3">
        <Icon name="lock" tone="primary" size="lg" />
        <View class="gap-1">
          <Text role="header" class="text-lg font-semibold text-foreground">
            {props.title}
          </Text>
          <Text class="text-sm text-muted-foreground">{props.help}</Text>
        </View>
      </View>
      {props.children}
    </View>
  );
}

/** Opens the vault with the master password or the PIN. */
export function UnlockForm(props: { autoFocus?: boolean }) {
  const proof = createProof();
  const unlock = action(async () => {
    const given = proof.read();
    if (!given) return;
    await call("vault.unlock", given);
    proof.edit("");
  }, proof.refuse);
  return (
    <View class="gap-4">
      <ProofField proof={proof} autoFocus={props.autoFocus} onSubmit={unlock.start} eager />
      <Button variant="primary" onPress={unlock.start} loading={unlock.busy()}>
        解锁
      </Button>
    </View>
  );
}

function RestoreButton() {
  const open = signal(false);
  return (
    <>
      <Button variant="ghost" onPress={() => open.set(true)}>
        从备份恢复…
      </Button>
      {open() ? <Restore onClose={() => open.set(false)} /> : null}
    </>
  );
}

function Setup() {
  const password = signal("");
  const again = signal("");
  const tried = signal(false);
  const failure = signal<string | null>(null);
  const short = () => (tried() && [...password()].length < 8 ? "至少 8 个字符" : null);
  const differs = () => (tried() && again() !== password() ? "两次输入不一致" : null);
  const create = action(async () => {
    tried.set(true);
    if (!short() && !differs()) await call("vault.create", { password: password() });
  }, (error) => failure.set(reason(error)));
  return (
    <Panel title="设置主密码" help="主机和私钥用它加密，只存在这台电脑上。忘记后无法找回。">
      <View class="gap-4">
        <Field label="主密码" masked autoFocus value={password()} onChange={password.set} error={short() ?? failure()} />
        <Field label="再输入一次" masked value={again()} onChange={again.set} error={differs()} onSubmit={create.start} />
        <Button variant="primary" onPress={create.start} loading={create.busy()}>
          开始使用
        </Button>
        <RestoreButton />
      </View>
    </Panel>
  );
}

export function Gate() {
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12" />
      <View class="flex-1 items-center justify-center pb-12">
        <If when={installing()}>
          <Panel title="正在更新" help="完成后会自动重新打开。">
            <Spinner />
          </Panel>
        </If>
        <If when={!installing() && !coreFault()} else={
          <Panel title="后台没有运行" help={coreFault() ?? ""}>
            <Button variant="primary" onPress={restart}>重新启动</Button>
          </Panel>
        }>
          <If when={coreState()} else={<Spinner />}>
            <If when={vault() === "missing"}>
              <Setup />
            </If>
            <If when={vault() === "locked"}>
              <Panel title="已锁定" help="解锁后，AI 客户端才能使用这里的主机。">
                <UnlockForm autoFocus />
              </Panel>
            </If>
            <If when={vault() === "corrupt"}>
              <Panel title="保险库无法读取" help="文件已损坏，或者由更新的版本创建。它在 %LOCALAPPDATA%\SSH Helper\vault.json。">
                <RestoreButton />
              </Panel>
            </If>
          </If>
        </If>
      </View>
      <View class="absolute bottom-0 left-0 p-3">
        <SchemeButton />
      </View>
    </View>
  );
}
