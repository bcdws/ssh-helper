import type { JSX, ViewRef } from "nsh";
import { createMotion, effect, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { IconButton } from "./Button";
import { field, fieldBorder } from "./tokens";

/** A control under its label, with its help or error line. */
export function Labeled(props: {
  label: string;
  help?: string;
  error?: string | null;
  class?: string;
  line?: (line: ViewRef | undefined) => void;
  children: JSX.Element;
}) {
  const message = () => props.error || props.help;
  return (
    <View class={`gap-1.5 ${props.class ?? ""}`}>
      <Text class="text-sm font-medium text-foreground">{props.label}</Text>
      {props.children}
      <If when={message()}>
        <Text ref={props.line} class={`text-xs ${props.error ? "text-destructive" : "text-muted-foreground"}`}>
          {message()}
        </Text>
      </If>
    </View>
  );
}

export function Field(props: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  help?: string;
  error?: string | null;
  placeholder?: string;
  masked?: boolean;
  multiline?: boolean;
  mono?: boolean;
  digits?: boolean;
  /** Shown to be read and copied. */
  readOnly?: boolean;
  /** The label is only spoken: the row around it shows it. */
  bare?: boolean;
  autoFocus?: boolean;
  /** Moves sideways once each time this changes: a refused password. */
  refused?: number;
  onSubmit?: () => void;
  onBlur?: () => void;
  /** Layout only. */
  class?: string;
}) {
  const line = signal<ViewRef | undefined>(undefined);
  const revealed = signal(false);
  const shake = createMotion();
  effect(() => {
    if (props.refused) shake.play("shake", { duration: 320 });
  });
  const input = () => (
    <View style={shake.style}>
      <Input
        value={props.value}
        onChange={({ value }) => props.onChange(value)}
        onSubmit={() => props.onSubmit?.()}
        onBlur={() => props.onBlur?.()}
        submitBehavior={props.multiline ? "newline" : "submit"}
        placeholder={props.placeholder}
        masked={props.masked && !revealed()}
        multiline={props.multiline}
        readonly={props.readOnly}
        autoFocus={props.autoFocus}
        autoCorrect={false}
        autoCapitalize="none"
        keyboardType={props.digits ? "number-pad" : "default"}
        accessibilityLabel={props.label}
        accessibilityState={{ invalid: !!props.error }}
        accessibilityDescribedBy={line() ?? null}
        class={`${field} ${fieldBorder(!!props.error)} bg-background placeholder:text-muted-foreground selection:bg-primary ${
          props.multiline ? "h-32 py-2" : ""
        } ${props.mono ? "font-mono" : ""} ${props.masked ? "pr-9" : ""}`}
      />
      <If when={props.masked}>
        <View class="absolute top-0.5 right-0.5">
          <IconButton
            icon={revealed() ? "eyeOff" : "eye"}
            label={revealed() ? "隐藏" : "显示"}
            onPress={() => revealed.update((on) => !on)}
          />
        </View>
      </If>
    </View>
  );
  return props.bare ? (
    <View class={props.class}>{input()}</View>
  ) : (
    <Labeled label={props.label} help={props.help} error={props.error} class={props.class} line={line.set}>
      {input()}
    </Labeled>
  );
}
