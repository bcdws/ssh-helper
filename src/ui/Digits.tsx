import type { ViewRef } from "nsh";
import { createMotion, effect, signal, View } from "nsh";
import { OtpInput } from "nsh/base";
import { Labeled } from "./Field";

/** A PIN, one cell per digit. */
export function Digits(props: {
  label: string;
  length: number;
  value: string;
  onChange: (value: string) => void;
  /** The last digit was typed. */
  onComplete?: (value: string) => void;
  help?: string;
  error?: string | null;
  autoFocus?: boolean;
  /** Moves sideways once each time this changes: a refused PIN. */
  refused?: number;
}) {
  const line = signal<ViewRef | undefined>(undefined);
  const shake = createMotion();
  effect(() => {
    if (props.refused) shake.play("shake", { duration: 320 });
  });
  return (
    <Labeled label={props.label} help={props.help} error={props.error} line={line.set}>
      <View style={shake.style} class="self-start">
        <OtpInput
          ref={(input) => {
            if (props.autoFocus) setTimeout(() => input.focus(), 0);
          }}
          masked
          length={props.length}
          value={props.value}
          onChange={({ value }) => props.onChange(value)}
          onComplete={({ value }) => props.onComplete?.(value)}
          accessibilityLabel={`${props.label}，${props.length} 位数字`}
          accessibilityDescribedBy={line() ?? null}
          class="flex-row"
          groupClass="flex-row gap-2"
          cellClass={`size-8 items-center justify-center rounded-(--radius) border text-sm text-foreground focus:border-ring ${
            props.error ? "border-destructive" : "border-input"
          }`}
          caretClass="h-4 w-px bg-foreground"
        />
      </View>
    </Labeled>
  );
}
