import { Text, View } from "nsh";
import { Select as Base } from "nsh/base";
import { Icon } from "./Icon";
import { Labeled } from "./Field";
import { field, focusRing, popup, popupEnding, popupItem, popupStarting } from "./tokens";

export interface Option {
  value: string;
  title: string;
}

export function Select(props: {
  label: string;
  options: Option[];
  value: string | null;
  onChange: (value: string) => void;
  placeholder?: string;
  error?: string | null;
  /** The label is only spoken: the row around it shows it. */
  bare?: boolean;
  class?: string;
}) {
  const chosen = () => props.options.find((option) => option.value === props.value)?.title;
  const control = () => (
    <Base
      items={props.options}
      value={props.value}
      onChange={({ value }) => value !== null && props.onChange(value)}
      accessibilityLabel={props.label}
      offset={4}
      popupClass={`max-h-72 ${popup}`}
      popupStartingClass={popupStarting}
      popupEndingClass={popupEnding}
      itemClass={`group ${popupItem}`}
      renderItem={(item) => (
        <View class="flex-1 flex-row items-center gap-3">
          <Text class="flex-1 truncate text-sm text-popover-foreground">
            {item.title}
          </Text>
          <View class="opacity-0 group-selected:opacity-100">
            <Icon name="check" size="sm" />
          </View>
        </View>
      )}
      trigger={
        <View
          class={`${field} ${props.error ? "border-destructive" : "border-control"} bg-secondary shadow-xs flex-row items-center justify-between gap-2 transition-colors duration-[120ms] hover:bg-accent active:bg-accent-active ${focusRing}`}
        >
          <Text class={`flex-1 truncate text-sm ${chosen() ? "text-foreground" : "text-muted-foreground"}`}>
            {chosen() ?? props.placeholder ?? "请选择"}
          </Text>
          <Icon name="chevronDown" tone="muted" size="sm" />
        </View>
      }
    />
  );
  return props.bare ? (
    <View class={props.class}>{control()}</View>
  ) : (
    <Labeled label={props.label} error={props.error} class={props.class}>
      {control()}
    </Labeled>
  );
}
