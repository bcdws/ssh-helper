import type { JSX } from "nsh";
import { cleanup, keymap, Scroll, signal, Text, View } from "nsh";
import { Dialog as Base } from "nsh/base";
import { Button } from "./Button";
import { holdShortcuts } from "./shortcut";

export function Dialog(props: {
  onClose: () => void;
  title: string;
  description?: string;
  /** What it is for, beside the way out. */
  action: string;
  onAction: () => void;
  busy?: boolean;
  disabled?: boolean;
  destructive?: boolean;
  /** The way out; null when only the action is left. */
  cancel?: string | null;
  /** Under the content: what went wrong, when no field shows it. */
  error?: string | null;
  /** For a list to choose from. */
  wide?: boolean;
  /** Fills the small window it is asked in, in place of what was there. */
  filling?: boolean;
  children?: JSX.Element;
}) {
  cleanup(holdShortcuts());
  const content = () => (
    <>
      <View class={`gap-1 px-6 pb-4 ${props.filling ? "pt-1" : "pt-5"}`}>
        <Text role="header" class="text-lg font-semibold text-popover-foreground">
          {props.title}
        </Text>
        <If when={props.description}>
          <Text class="text-sm text-muted-foreground">{props.description}</Text>
        </If>
      </View>
      <Scroll class="min-h-0 shrink" contentClass="gap-4 px-6 pt-1 pb-6" fadingEdgeLength={24}>
        {props.children}
        <If when={props.error}>
          <Text class="text-sm text-destructive">{props.error}</Text>
        </If>
      </Scroll>
      <View class="flex-row justify-end gap-2 border-t border-border bg-card px-6 py-3">
        <If when={props.cancel !== null}>
          <Button onPress={props.onClose}>{props.cancel ?? "取消"}</Button>
        </If>
        <Button variant={props.destructive ? "destructive" : "primary"} onPress={props.onAction} loading={props.busy} disabled={props.disabled}>
          {props.action}
        </Button>
      </View>
    </>
  );
  if (props.filling) {
    keymap.bind("escape", () => props.onClose());
    return <View>{content()}</View>;
  }
  return (
    <Base
      open
      onOpenChange={({ open }) => !open && props.onClose()}
      closeOnBackdropPress={false}
      animation="fade"
      accessibilityLabel={props.title}
      accessibilityDescription={props.description}
      backdropClass="bg-scrim"
      class={`m-auto max-h-[92%] ${props.wide ? "w-[560px]" : "w-[440px]"} max-w-[92%] overflow-hidden rounded-xl border border-border bg-popover shadow-2xl`}
    >
      {content()}
    </Base>
  );
}

interface Question {
  title: string;
  description: string;
  /** To be compared character by character. */
  code?: string;
  action: string;
}
const asked = signal<(Question & { answer: (yes: boolean) => void }) | null>(null);

/** Asks before something that cannot be undone. Shown by `Confirmer`. */
export function confirm(question: Question): Promise<boolean> {
  asked()?.answer(false);
  return new Promise((resolve) => {
    asked.set({
      ...question,
      answer(yes) {
        asked.set(null);
        resolve(yes);
      },
    });
  });
}

/** Where `confirm` asks. Going away, by locking or closing the window, is a no. */
export function Confirmer() {
  cleanup(() => asked()?.answer(false));
  return (
    <If when={asked()}>
      {(question) => (
        <Dialog
          onClose={() => question().answer(false)}
          title={question().title}
          description={question().description}
          action={question().action}
          onAction={() => question().answer(true)}
          destructive
        >
          <If when={question().code}>
            <Text class="font-mono text-xs text-foreground select-text">{question().code}</Text>
          </If>
        </Dialog>
      )}
    </If>
  );
}
