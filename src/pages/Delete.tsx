// Asks before a host or a key is deleted, and offers to delete the key's files on this computer too.
import { signal, Text, View } from "nsh";
import { call, reason } from "../core/store";
import type { KeyFile } from "../core/types";
import { Button, Checkbox, Dialog, Notice, notify, Spinner } from "../ui";
import { action } from "../ui/action";

export function Delete(props: {
  title: string;
  description: string;
  /** The key whose files are looked for; a host may have none. */
  keyId: string | null;
  /** Said when the files go too. */
  warning?: string;
  /** Answers with the files that could not be deleted. */
  run: (files: boolean) => Promise<{ left: string[] }>;
  onClose: () => void;
}) {
  const found = signal<KeyFile[] | null>(null);
  const failure = signal<string | null>(null);
  const too = signal(false);
  if (props.keyId) call("key.files", { id: props.keyId }).then(found.set, (error) => failure.set(reason(error)));
  const users = () => [...new Set((found() ?? []).flatMap((file) => file.users))];
  const remove = action(async () => {
    // What was asked for goes on after the row that opened this is gone.
    const { run, onClose } = props;
    const { left } = await run(too());
    onClose();
    if (left.length) notify("error", `没能删除 ${left.join("、")}，请手动删除`);
  });
  return (
    <Dialog
      open
      onClose={props.onClose}
      title={props.title}
      description={props.description}
      footer={
        <>
          <Button onPress={props.onClose}>取消</Button>
          <Button variant="destructive" onPress={remove.start} loading={remove.busy()}>
            删除
          </Button>
        </>
      }
    >
      <If when={props.keyId && !found() && !failure()}>
        <View class="flex-row items-center gap-2">
          <Spinner size="sm" />
          <Text class="text-sm text-muted-foreground">正在查找本机的密钥文件</Text>
        </View>
      </If>
      <If when={failure()}>
        <Text class="text-sm text-destructive">{`没能查找本机的密钥文件：${failure()}`}</Text>
      </If>
      <If when={found()?.length === 0}>
        <Text class="text-sm text-muted-foreground">本机的 ~/.ssh 里没有找到这把密钥的文件。</Text>
      </If>
      <If when={found()?.length}>
        <View class="gap-2">
          <Checkbox label="同时删除本机的密钥文件" checked={too()} onChange={too.set} disabled={remove.busy()} />
          <View class="gap-1 pl-6">
            <Each of={found() ?? []} key={(file) => `${file.source} ${file.path}`}>
              {(file) => (
                <Text class="font-mono text-xs text-muted-foreground select-text">{`${file().source}  ${file().path}`}</Text>
              )}
            </Each>
          </View>
        </View>
      </If>
      <If when={too() && (props.warning || users().length)}>
        <Notice tone="warning">
          <If when={props.warning}>
            <Text class="text-sm text-foreground">{props.warning}</Text>
          </If>
          <If when={users().length}>
            <Text class="text-sm text-foreground">
              {`SSH 配置里的 ${users().join("、")} 还在用这些文件，删除后本机的 ssh 和 git 连不上它们。配置不会改动。`}
            </Text>
          </If>
        </Notice>
      </If>
    </Dialog>
  );
}
