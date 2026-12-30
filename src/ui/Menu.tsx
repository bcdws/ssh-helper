import { Text, View } from "nsh";
import { Menu as Base, MenuItem } from "nsh/base";
import { Icon, type IconName } from "./Icon";
import { focusRing, popup, popupEnding, popupItem, popupStarting, press } from "./tokens";

export interface Action {
  label: string;
  icon: IconName;
  onSelect: () => void;
  destructive?: boolean;
  disabled?: boolean;
}

/** Secondary commands behind an ellipsis. */
export function MoreMenu(props: { label: string; actions: readonly Action[] }) {
  return (
    <Base
      align="end"
      offset={4}
      popupClass={`min-w-36 ${popup}`}
      popupStartingClass={popupStarting}
      popupEndingClass={popupEnding}
      trigger={
        <View
          accessibilityLabel={props.label}
          class={`size-7 items-center justify-center rounded-(--radius) hover:bg-accent active:bg-accent-active aria-expanded:bg-accent ${press} ${focusRing}`}
        >
          <Icon name="ellipsis" tone="muted" />
        </View>
      }
    >
      <Each of={props.actions} key={(action) => action.label}>
        {(action) => (
          <MenuItem onSelect={() => action().onSelect()} disabled={action().disabled} class={popupItem}>
            <Icon name={action().icon} tone={action().destructive ? "destructive" : "muted"} size="sm" />
            <Text class={`text-sm ${action().destructive ? "text-destructive" : "text-popover-foreground"}`}>
              {action().label}
            </Text>
          </MenuItem>
        )}
      </Each>
    </Base>
  );
}
