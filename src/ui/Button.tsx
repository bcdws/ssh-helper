import { Text } from "nsh";
import { Button as Base, Tooltip } from "nsh/base";
import { Icon, type IconName, type Tone } from "./Icon";
import { Spinner } from "./Spinner";
import { focusRing, press } from "./tokens";

/** `primary`: what the page or dialog is for, one at a time. `secondary`: everything else.
 * `destructive`: confirms a deletion. `ghost`: a way out beside a stronger one. */
type Variant = "primary" | "secondary" | "ghost" | "destructive";

const SURFACE: Record<Variant, string> = {
  primary: "bg-primary hover:bg-primary-hover active:bg-primary-active",
  secondary: "border border-input bg-secondary hover:bg-accent active:bg-accent-active",
  ghost: "hover:bg-accent active:bg-accent-active aria-expanded:bg-accent",
  destructive: "bg-destructive hover:bg-destructive-hover active:bg-destructive-hover",
};
const LABEL: Record<Variant, string> = {
  primary: "text-primary-foreground",
  secondary: "text-secondary-foreground",
  ghost: "text-foreground",
  destructive: "text-destructive-foreground",
};
const ICON: Partial<Record<Variant, Tone>> = { primary: "onPrimary", destructive: "onDestructive" };

export function Button(props: {
  children: string;
  onPress: () => void;
  variant?: Variant;
  size?: "sm" | "md";
  icon?: IconName;
  disabled?: boolean;
  /** Keeps its size, takes no presses. */
  loading?: boolean;
  /** Layout only. */
  class?: string;
}) {
  const variant = () => props.variant ?? "secondary";
  const size = () => (props.size === "sm" ? "min-h-7 px-2.5" : "min-h-8 px-3");
  const tone = () => ICON[variant()] ?? "default";
  return (
    <Base
      onPress={props.onPress}
      disabled={props.disabled || props.loading}
      accessibilityState={{ busy: !!props.loading }}
      class={`flex-row items-center justify-center gap-1.5 rounded-(--radius) ${size()} ${SURFACE[variant()]} ${press} ${focusRing} ${props.class ?? ""}`}
    >
      <If when={props.loading}>
        <Spinner tone={tone()} size="sm" />
      </If>
      <If when={props.loading ? undefined : props.icon}>{(name) => <Icon name={name()} tone={tone()} size="sm" />}</If>
      <Text class={`truncate text-sm font-medium ${LABEL[variant()]}`}>
        {props.children}
      </Text>
    </Base>
  );
}

export function IconButton(props: {
  icon: IconName;
  label: string;
  onPress?: () => void;
  tone?: Tone;
  disabled?: boolean;
}) {
  return (
    <Base
      onPress={() => props.onPress?.()}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      class={`size-7 items-center justify-center rounded-(--radius) ${SURFACE.ghost} ${press} ${focusRing} active:scale-95`}
      tooltip={
        <Tooltip
          offset={6}
          class="rounded-sm bg-foreground px-2 py-1 transition-opacity duration-[120ms]"
          startingClass="opacity-0"
          endingClass="opacity-0"
        >
          <Text class="text-xs text-background">{props.label}</Text>
        </Tooltip>
      }
    >
      <Icon name={props.icon} tone={props.tone ?? "default"} />
    </Base>
  );
}
