// The main window while the vault is open: navigation beside one page.
import { Text, View, windowSize } from "nsh";
import { Button as Base, Tab, Tabs, TitleBar, Tooltip } from "nsh/base";
import { approvals, call, server } from "./core/store";
import { update, updateShown } from "./core/updates";
import { page, type PageName, show } from "./core/view";
import { Activity } from "./pages/Activity";
import { Clients } from "./pages/Clients";
import { Hosts } from "./pages/Hosts";
import { Keys } from "./pages/Keys";
import { Settings } from "./pages/Settings";
import { Update } from "./pages/Update";
import { Brand, Button, Confirmer, Dot, Icon, IconButton, type IconName, keyLabel, SchemeButton, shortcut } from "./ui";
import { action } from "./ui/action";
import { focusRing, tooltip } from "./ui/tokens";

const PAGES: Record<PageName, { title: string; icon: IconName; view: typeof Hosts }> = {
  hosts: { title: "主机", icon: "server", view: Hosts },
  keys: { title: "密钥", icon: "key", view: Keys },
  activity: { title: "活动", icon: "activity", view: Activity },
  clients: { title: "客户端", icon: "plug", view: Clients },
  settings: { title: "设置", icon: "settings", view: Settings },
};
const NAMES = Object.keys(PAGES) as PageName[];
const keysOf = (name: PageName) => `mod+${NAMES.indexOf(name) + 1}`;

// Below this the navigation keeps only its icons, for the list and what is chosen in it.
const WIDE = 920;
const wide = () => windowSize().width >= WIDE;

/** To the requests, when some wait: they are what the user comes for. */
function open(name: PageName) {
  if (name === "activity" && approvals().length && page() !== "activity") show("activity");
  else page.set(name);
}

function Destination(props: { name: PageName }) {
  const { title, icon } = PAGES[props.name];
  const count = () => (props.name === "activity" ? approvals().length : 0);
  return (
    <Tab
      selected={page() === props.name}
      onPress={() => open(props.name)}
      accessibilityLabel={title}
      accessibilityDescription={count() ? `${count()} 个等待批准` : undefined}
      class={`group h-9 flex-row items-center gap-3 rounded-(--radius) px-2.5 transition-colors duration-[120ms] hover:bg-accent-active/50 active:bg-accent-active selected:hover:bg-transparent ${focusRing}`}
      tooltip={
        <Tooltip placement="right" offset={6} {...tooltip}>
          <Text class="text-xs text-background">{`${wide() ? "" : `${title}  `}${keyLabel(keysOf(props.name))}`}</Text>
        </Tooltip>
      }
    >
      <Icon name={icon} tone={page() === props.name ? "primary" : "muted"} />
      <If when={wide()}>
        <Text class="flex-1 text-sm text-sidebar-foreground group-selected:font-semibold">{title}</Text>
        <If when={count()}>
          <View class="min-w-5 items-center rounded-full bg-warning-fill px-1.5">
            <Text class="text-xs font-semibold text-warning-foreground tabular-nums">{String(count())}</Text>
          </View>
        </If>
      </If>
      <If when={!wide() && count()}>
        <View class="absolute top-1.5 right-1.5 size-2 rounded-full bg-warning-fill" />
      </If>
    </Tab>
  );
}

/** Whether an AI can reach the app now; leads to where that is set up. */
function Connection() {
  const clients = () => server()?.clients.length ?? 0;
  const text = () => (!server()?.running ? "服务没有运行" : clients() ? `${clients()} 个客户端已连接` : "没有客户端连接");
  const tone = () => (!server()?.running ? "destructive" : clients() ? "success" : "muted");
  return (
    <Base
      onPress={() => page.set("clients")}
      accessibilityLabel={text()}
      class={`h-8 flex-row items-center gap-2.5 rounded-(--radius) px-2.5 transition-colors duration-[120ms] hover:bg-accent-active/50 active:bg-accent-active ${focusRing}`}
    >
      <View class="size-4 items-center justify-center">
        <Dot tone={tone()} />
      </View>
      <If when={wide()}>
        <Text class="flex-1 truncate text-xs text-muted-foreground">{text()}</Text>
      </If>
    </Base>
  );
}

function Sidebar() {
  const lock = action(() => call("vault.lock", {}));
  shortcut("mod+l", lock.start);
  for (const name of NAMES) shortcut(keysOf(name), () => open(name));
  return (
    <View class={`${wide() ? "w-48" : "w-14"}`}>
      <TitleBar class="h-12">
        <View class="flex-row items-center gap-2 px-4.5">
          <Brand />
          <If when={wide()}>
            <Text class="text-sm font-semibold text-sidebar-foreground">SSH Helper</Text>
          </If>
        </View>
      </TitleBar>
      <Tabs
        orientation="vertical"
        accessibilityLabel="导航"
        class="flex-1 gap-1 px-2.5 pt-2"
        indicatorClass="inset-x-2.5 rounded-(--radius) bg-sidebar-selected shadow-xs"
      >
        <Each of={NAMES}>{(name) => <Destination name={name()} />}</Each>
      </Tabs>
      <View class="gap-2 p-2.5">
        <If when={update()}>
          {(next) => (
            <If when={wide()} else={
              <IconButton icon="download" label={`更新到 ${next().version}…`} onPress={() => updateShown.set(true)} />
            }>
              <Button icon="download" onPress={() => updateShown.set(true)}>
                {`更新到 ${next().version}…`}
              </Button>
            </If>
          )}
        </If>
        <Connection />
        <View class={wide() ? "flex-row items-center gap-1.5" : "items-center gap-1"}>
          <If when={wide()} else={<IconButton icon="lock" label="锁定" onPress={lock.start} />}>
            <Button icon="lock" class="flex-1" onPress={lock.start} loading={lock.busy()}>
              锁定
            </Button>
          </If>
          <SchemeButton />
        </View>
      </View>
    </View>
  );
}

export function Shell() {
  return (
    <View class="min-h-0 flex-1 flex-row bg-sidebar">
      <Sidebar />
      {/* One sheet over the navigation, whatever the page is made of. */}
      <View class="min-h-0 min-w-0 flex-1 overflow-hidden rounded-l-xl border-l border-border bg-background">
        {(() => {
          const View = PAGES[page()].view;
          return <View />;
        })()}
      </View>
      {updateShown() && update() ? <Update /> : null}
      <Confirmer />
    </View>
  );
}
