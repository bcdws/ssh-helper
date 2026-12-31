// A list beside the one thing chosen in it.
import type { InputRef, JSX } from "nsh";
import { Scroll, Text, View } from "nsh";
import { Input, Tab, Tabs, TitleBar } from "nsh/base";
import { IconButton } from "./Button";
import { Icon, type IconName } from "./Icon";
import { type Action, ContextMenu } from "./Menu";
import { keyLabel, shortcut } from "./shortcut";
import { type DotTone, Tile } from "./Surface";
import { focusRing } from "./tokens";

function Search(props: { label: string; value: string; onChange: (value: string) => void }) {
  let input: InputRef | undefined;
  shortcut("mod+f", () => input?.focus());
  return (
    <View>
      <Input
        ref={(node) => {
          input = node;
        }}
        value={props.value}
        onChange={({ value }) => props.onChange(value)}
        placeholder={props.label}
        autoCorrect={false}
        autoCapitalize="none"
        accessibilityLabel={props.label}
        class={`h-8 rounded-(--radius) border border-transparent bg-muted ps-8 pe-14 text-sm text-foreground transition-colors duration-[120ms] hover:bg-accent focus-visible:border-ring focus-visible:bg-background placeholder:text-muted-foreground selection:bg-primary`}
      />
      <View class="absolute inset-y-0 left-2.5 justify-center pointer-events-none">
        <Icon name="search" tone="muted" size="sm" />
      </View>
      <If
        when={props.value}
        else={
          <View class="absolute inset-y-0 right-2.5 justify-center pointer-events-none">
            <Text class="text-xs text-muted-foreground">{keyLabel("mod+f")}</Text>
          </View>
        }
      >
        <View class="absolute top-0.5 right-0.5">
          <IconButton icon="x" label="清除搜索" onPress={() => props.onChange("")} />
        </View>
      </If>
    </View>
  );
}

/** `list` on the left under its title and search, the chosen item on the right. */
export function Split(props: {
  title: string;
  count?: number;
  action?: JSX.Element;
  search: string;
  onSearch: (value: string) => void;
  searchLabel: string;
  /** Between the search and the list. */
  filter?: JSX.Element;
  list: JSX.Element;
  children: JSX.Element;
}) {
  return (
    <View class="min-h-0 flex-1 flex-row">
      <View class="min-h-0 w-64 border-r border-border bg-panel lg:w-72">
        <TitleBar class="h-12">
          <View class="min-w-0 flex-1 flex-row items-center gap-2 ps-5 pe-3">
            <Text role="header" class="text-lg font-semibold text-foreground">
              {props.title}
            </Text>
            <Text class="flex-1 text-sm text-muted-foreground tabular-nums">{props.count ? String(props.count) : ""}</Text>
            {props.action}
          </View>
        </TitleBar>
        <View class="gap-2.5 px-3 pt-1 pb-2">
          <Search label={props.searchLabel} value={props.search} onChange={props.onSearch} />
          {props.filter}
        </View>
        <Scroll class="min-h-0 flex-1" contentClass="px-3 pt-1 pb-3" fadingEdgeLength={12}>
          {props.list}
        </Scroll>
      </View>
      <View class="min-h-0 min-w-0 flex-1 bg-background">{props.children}</View>
    </View>
  );
}

/** What the detail side is about, in the window's top row, over its content. */
export function Detail(props: {
  title: string;
  status?: JSX.Element;
  /** What kind of thing it is, large, with its state's color. */
  icon?: IconName;
  tone?: DotTone;
  /** The line under the title. */
  under?: JSX.Element;
  /** The content fills the page and does not scroll. */
  bare?: boolean;
  children: JSX.Element;
}) {
  return (
    <View class="min-h-0 flex-1">
      <TitleBar class={props.icon ? "pt-3 pb-4" : "h-12"}>
        <View class="min-w-0 flex-1 flex-row items-center gap-3.5 px-6">
          <If when={props.icon}>{(icon) => <Tile icon={icon()} tone={props.tone} size="lg" />}</If>
          <View class="min-w-0 flex-1 gap-0.5">
            <View class="flex-row items-center gap-2.5">
              <Text role="header" class={`min-w-0 shrink truncate font-semibold text-foreground ${props.icon ? "text-xl" : "text-lg"}`}>
                {props.title}
              </Text>
              {props.status}
            </View>
            {props.under}
          </View>
        </View>
      </TitleBar>
      {props.bare ? (
        props.children
      ) : (
        <Scroll class="min-h-0 flex-1" contentClass="px-6 pt-2 pb-8" fadingEdgeLength={{ start: 12 }}>
          <View class="w-full max-w-2xl gap-6">{props.children}</View>
        </Scroll>
      )}
    </View>
  );
}

/** The rows of a list, one of them chosen; the arrow keys move between them. */
export function Rows(props: { label: string; children: JSX.Element }) {
  return (
    <Tabs orientation="vertical" accessibilityLabel={props.label} class="gap-0.5" indicatorClass="inset-x-0 rounded-(--radius) bg-selected">
      {props.children}
    </Tabs>
  );
}

export function RowsTitle(props: { children: string }) {
  return (
    <Text role="header" class="px-2.5 pt-2 pb-1 text-xs font-medium text-muted-foreground">
      {props.children}
    </Text>
  );
}

/** Nothing is left of the list. */
export function NoMatch() {
  return <Text class="px-2.5 py-6 text-center text-sm text-muted-foreground">没有符合的</Text>;
}

export function ListRow(props: {
  /** What it is called; the rest is said after it. */
  name: string;
  about?: string;
  selected: boolean;
  onPress: () => void;
  actions?: readonly Action[];
  children: JSX.Element;
}) {
  const row = () => (
    <Tab
      selected={props.selected}
      onPress={props.onPress}
      accessibilityLabel={props.name}
      accessibilityDescription={props.about}
      class={`group min-h-13 flex-row items-center gap-3 rounded-(--radius) px-2.5 py-2 transition-colors duration-[120ms] hover:bg-accent/70 active:bg-accent-active selected:hover:bg-transparent ${focusRing}`}
    >
      {props.children}
    </Tab>
  );
  return props.actions ? <ContextMenu actions={props.actions}>{row()}</ContextMenu> : row();
}
