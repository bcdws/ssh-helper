import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { Menu as Base, ContextMenu as BaseContextMenu, MenuItem } from "nsh/base";
import { Icon, type IconName } from "./Icon";
import { focusRing, popup, popupEnding, popupItem, popupStarting, press } from "./tokens";

export interface Action {
  label: string;
  icon: IconName;
  onSelect: () => void;
  /** Its keys, as `keyLabel` shows them. */
  keys?: string;
  destructive?: boolean;
  disabled?: boolean;
}

const surface = {
  offset: 4,
  popupClass: `min-w-44 ${popup}`,
  popupStartingClass: popupStarting,
  popupEndingClass: popupEnding,
};

function Items(props: { actions: readonly Action[] }) {
  return (
    <Each of={props.actions} key={(action) => action.label}>
      {(action) => (
        <MenuItem onSelect={() => action().onSelect()} disabled={action().disabled} destructive={action().destructive} class={popupItem}>
          <Icon name={action().icon} tone={action().destructive ? "destructive" : "muted"} size="sm" />
          <Text class={`flex-1 text-sm ${action().destructive ? "text-destructive" : "text-popover-foreground"}`}>{action().label}</Text>
          <If when={action().keys}>
            <Text class="ps-4 text-xs text-muted-foreground">{action().keys}</Text>
          </If>
        </MenuItem>
      )}
    </Each>
  );
}

/** Secondary commands behind an ellipsis. */
export function MoreMenu(props: { label: string; actions: readonly Action[] }) {
  return (
    <Base
      align="end"
      {...surface}
      trigger={
        <View
          accessibilityLabel={props.label}
          class={`size-8 items-center justify-center rounded-(--radius) hover:bg-accent active:bg-accent-active aria-expanded:bg-accent ${press} ${focusRing}`}
        >
          <Icon name="ellipsis" />
        </View>
      }
    >
      <Items actions={props.actions} />
    </Base>
  );
}

/** The ways to add something, behind the page's main button. */
export function AddMenu(props: { label: string; actions: readonly Action[] }) {
  return (
    <Base
      align="end"
      {...surface}
      trigger={
        <View
          accessibilityLabel={props.label}
          class={`h-7 flex-row items-center gap-1 rounded-(--radius) bg-primary ps-2 pe-2.5 shadow-xs hover:bg-primary-hover active:bg-primary-active aria-expanded:bg-primary-active ${press} ${focusRing}`}
        >
          <Icon name="plus" tone="onPrimary" size="sm" />
          <Text class="text-sm font-medium text-primary-foreground">添加</Text>
        </View>
      }
    >
      <Items actions={props.actions} />
    </Base>
  );
}

/** The commands of what is under the pointer; all of them are elsewhere too. */
export function ContextMenu(props: { actions: readonly Action[]; children: JSX.Element }) {
  return (
    <BaseContextMenu {...surface} trigger={props.children}>
      <Items actions={props.actions} />
    </BaseContextMenu>
  );
}
