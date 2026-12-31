import { Text, View } from "nsh";
import { Checkbox as BaseCheckbox, Switch as BaseSwitch } from "nsh/base";
import { Icon } from "./Icon";
import { focusRing } from "./tokens";

export function Switch(props: { label: string; checked: boolean; onChange: (on: boolean) => void }) {
  return (
    <BaseSwitch
      checked={props.checked}
      onChange={({ checked }) => props.onChange(checked)}
      accessibilityLabel={props.label}
      class={`rounded-full ${focusRing}`}
      trackClass="w-9 rounded-full bg-input p-0.5 transition-colors duration-[160ms] hover:bg-muted-foreground checked:bg-primary disabled:opacity-50"
      thumbClass="size-4 rounded-full bg-background shadow-xs transition-transform duration-[160ms] checked:translate-x-4 motion-reduce:transition-none"
    />
  );
}

export function Checkbox(props: {
  label: string;
  /** A second, quieter line. */
  detail?: string;
  /** Something wrong with it, under both. */
  warning?: string | null;
  checked: boolean;
  /** Some of what it stands for is. */
  partly?: boolean;
  onChange: (on: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <BaseCheckbox
      checked={props.checked}
      indeterminate={!!props.partly}
      disabled={props.disabled}
      onChange={({ checked }) => props.onChange(checked)}
      class={`flex-row items-start gap-2.5 rounded-xs disabled:opacity-50 ${focusRing}`}
      indicatorClass="mt-0.5 size-4 items-center justify-center rounded-xs border border-input bg-background transition-colors duration-[120ms] hover:border-muted-foreground checked:border-primary checked:bg-primary indeterminate:border-primary indeterminate:bg-primary"
      indicator={
        <If when={props.checked || props.partly}>
          <Icon name={props.partly ? "minus" : "check"} tone="onPrimary" size="sm" />
        </If>
      }
    >
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.label}</Text>
        <If when={props.detail}>
          <Text class="text-xs text-muted-foreground">{props.detail}</Text>
        </If>
        <If when={props.warning}>
          <Text class="text-xs text-warning">{props.warning}</Text>
        </If>
      </View>
    </BaseCheckbox>
  );
}
