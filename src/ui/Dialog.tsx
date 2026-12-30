import type { JSX } from "nsh";
import { cleanup, Scroll, signal, Text, View } from "nsh";
import { Dialog as Base } from "nsh/base";
import { Button } from "./Button";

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
  children?: JSX.Element;
}) {
  return (
    <Base
      open
      onOpenChange={({ open }) => !open && props.onClose()}
      closeOnBackdropPress={false}
      animation="fade"
      accessibilityLabel={props.title}
      accessibilityDescription={props.description}
      backdropClass="bg-scrim"
      class="m-auto max-h-[92%] w-[440px] max-w-[92%] overflow-hidden rounded-lg border border-border bg-popover shadow-xl"
    >
      <View class="gap-1 px-5 pt-5 pb-4">
        <Text role="header" class="text-base font-semibold text-popover-foreground">
          {props.title}
        </Text>
        <If when={props.description}>
          <Text class="text-sm text-muted-foreground">{props.description}</Text>
        </If>
      </View>
      <Scroll class="min-h-0 shrink" contentClass="gap-4 px-5 pt-1 pb-5" fadingEdgeLength={24}>
        {props.children}
        <If when={props.error}>
          <Text class="text-sm text-destructive">{props.error}</Text>
        </If>
      </Scroll>
      <View class="flex-row justify-end gap-2 border-t border-border px-5 py-3">
        <If when={props.cancel !== null}>
          <Button onPress={props.onClose}>{props.cancel ?? "取消"}</Button>
        </If>
        <Button variant={props.destructive ? "destructive" : "primary"} onPress={props.onAction} loading={props.busy} disabled={props.disabled}>
          {props.action}
        </Button>
      </View>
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
