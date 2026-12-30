import type { JSX } from "nsh";
import { Scroll, Text, View } from "nsh";
import { AlertDialog, Dialog as Base } from "nsh/base";

export function Dialog(props: {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  /** Cancel, then the primary action. */
  footer: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    <Base
      open={props.open}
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
      </Scroll>
      <View class="flex-row justify-end gap-2 border-t border-border px-5 py-3">{props.footer}</View>
    </Base>
  );
}

/** Asks before something that cannot be undone. */
export async function confirm(options: { title: string; description: string; action: string }): Promise<boolean> {
  const { action } = await AlertDialog.show({
    title: options.title,
    description: options.description,
    actions: [
      { id: "cancel", label: "取消", role: "cancel" },
      { id: "yes", label: options.action, role: "destructive" },
    ],
  });
  return action === "yes";
}
