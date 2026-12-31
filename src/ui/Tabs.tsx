import { Text } from "nsh";
import { Tab, Tabs as Base } from "nsh/base";
import { focusRing } from "./tokens";

/** A segmented control: one selection that slides to the chosen segment. */
export function Segments<T extends string>(props: {
  label: string;
  options: readonly { value: T; title: string }[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <Base
      orientation="horizontal"
      accessibilityLabel={props.label}
      class="flex-row self-start rounded-(--radius) bg-accent p-0.5"
      indicatorClass="inset-y-0.5 rounded-sm bg-segment shadow-xs"
    >
      <Each of={props.options} key={(option) => option.value}>
        {(option) => (
          <Tab
            selected={props.value === option().value}
            onPress={() => props.onChange(option().value)}
            class={`group min-h-7 justify-center rounded-sm px-3 ${focusRing}`}
          >
            <Text class="text-sm text-muted-foreground transition-colors duration-[120ms] group-hover:text-foreground group-selected:font-medium group-selected:text-foreground">
              {option().title}
            </Text>
          </Tab>
        )}
      </Each>
    </Base>
  );
}
