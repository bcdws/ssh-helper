import { Text, View } from "nsh";
import { Radio, RadioGroup } from "nsh/base";
import { Labeled } from "./Field";
import { Badge } from "./Surface";
import { focusRing } from "./tokens";

/** One of a few options that need a word of explanation, all in view. */
export function Choice<T extends string>(props: {
  label: string;
  options: readonly { value: T; title: string; tag?: string; detail: string }[];
  value: T;
  onChange: (value: T) => void;
  /** The label is only spoken: what is around it shows it. */
  bare?: boolean;
}) {
  const group = () => (
    <RadioGroup axis="vertical" accessibilityLabel={props.label} class="gap-2">
      <Each of={props.options} key={(option) => option.value}>
        {(option) => (
          <Radio
            checked={props.value === option().value}
            onChange={() => props.onChange(option().value)}
            accessibilityLabel={option().title}
            accessibilityDescription={option().detail}
            class={`group flex-row items-start gap-3 rounded-lg border border-transparent bg-card px-4 py-3 transition-colors duration-[120ms] hover:bg-accent active:bg-accent-active checked:border-primary checked:bg-selected/50 ${focusRing}`}
          >
            <View class="mt-0.5 size-4 items-center justify-center rounded-full border border-input bg-background group-checked:border-primary">
              <View class="size-2 rounded-full bg-primary opacity-0 transition-opacity duration-[120ms] group-checked:opacity-100" />
            </View>
            <View class="min-w-0 flex-1 gap-0.5">
              <View class="flex-row items-center gap-2">
                <Text class="text-sm font-medium text-foreground">{option().title}</Text>
                <If when={option().tag}>{(tag) => <Badge>{tag()}</Badge>}</If>
              </View>
              <Text class="text-xs text-muted-foreground">{option().detail}</Text>
            </View>
          </Radio>
        )}
      </Each>
    </RadioGroup>
  );
  return props.bare ? group() : <Labeled label={props.label}>{group()}</Labeled>;
}
