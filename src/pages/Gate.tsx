// The small window while the vault is not open: first setup, unlock, or what went wrong.
import type { JSX } from "nsh";
import { signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { call, coreFault, coreState, reason, restart, vault } from "../core/store";
import { Brand, Button, Field, SchemeButton, Spinner } from "../ui";
import { action } from "../ui/action";
import { installing } from "../core/updates";
import { Restore } from "./Backup";
import { createProof, ProofField } from "./Proof";

function Panel(props: { title: string; help: string; children: JSX.Element }) {
  return (
    <View class="gap-6 px-8 pt-1 pb-8">
      <View class="gap-4">
        <Brand size="lg" />
        <View class="gap-1">
          <Text role="header" class="text-xl font-semibold text-foreground">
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
      <ProofField proof={proof} autoFocus={props.autoFocus} onSubmit={unlock.start} />
      <Button variant="primary" onPress={unlock.start} loading={unlock.busy()}>
        解锁
      </Button>
    </View>
  );
}

function RestoreButton(props: { onPress: () => void }) {
  return (
    <Button variant="ghost" onPress={props.onPress}>
      从备份恢复…
    </Button>
  );
}

function Setup(props: { onRestore: () => void }) {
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
        <RestoreButton onPress={props.onRestore} />
      </View>
    </Panel>
  );
}

/** What the window says; as tall as that needs. */
export function Gate() {
  const restoring = signal(false);
  const restore = () => restoring.set(true);
  return (
    <View class="bg-background">
      <TitleBar class="h-12">
        <View class="flex-1 flex-row justify-end">
          <SchemeButton />
        </View>
      </TitleBar>
      <If when={installing()}>
        <Panel title="正在更新" help="完成后会自动重新打开。">
          <Spinner />
        </Panel>
      </If>
      <If when={!installing() && coreFault()}>
        <Panel title="后台没有运行" help={coreFault() ?? ""}>
          <Button variant="primary" onPress={restart}>重新启动</Button>
        </Panel>
      </If>
      <If when={!installing() && !coreFault()}>
        <If when={coreState()} else={
          <View class="h-48 items-center justify-center pb-12">
            <Spinner />
          </View>
        }>
          <If when={restoring() && vault() !== "locked"} else={
            <>
              <If when={vault() === "missing"}>
                <Setup onRestore={restore} />
              </If>
              <If when={vault() === "locked"}>
                <Panel title="已锁定" help="解锁后，AI 客户端才能使用这里的主机。">
                  <UnlockForm autoFocus />
                </Panel>
              </If>
              <If when={vault() === "corrupt"}>
                <Panel title="保险库无法读取" help="文件已损坏，或者由更新的版本创建。它在 %LOCALAPPDATA%\SSH Helper\vault.json。">
                  <RestoreButton onPress={restore} />
                </Panel>
              </If>
            </>
          }>
            <Restore filling onClose={() => restoring.set(false)} />
          </If>
        </If>
      </If>
    </View>
  );
}
