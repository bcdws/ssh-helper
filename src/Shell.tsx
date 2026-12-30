// The main window while the vault is open: navigation beside one page.
import { signal, Text, View } from "nsh";
import { Tab, Tabs, TitleBar } from "nsh/base";
import { approvals, call, server } from "./core/store";
import { update, updateShown } from "./core/updates";
import { Activity } from "./pages/Activity";
import { Approvals } from "./pages/Approvals";
import { Clients } from "./pages/Clients";
import { Hosts } from "./pages/Hosts";
import { Keys } from "./pages/Keys";
import { Settings } from "./pages/Settings";
import { Update } from "./pages/Update";
import { Button, Confirmer, Dot, Icon, type IconName, SchemeButton } from "./ui";
import { action } from "./ui/action";
import { focusRing } from "./ui/tokens";

const PAGES = {
  hosts: { title: "主机", icon: "server", view: Hosts },
  keys: { title: "密钥", icon: "key", view: Keys },
  approvals: { title: "审批", icon: "shield", view: Approvals },
  clients: { title: "客户端", icon: "plug", view: Clients },
  activity: { title: "活动", icon: "activity", view: Activity },
  settings: { title: "设置", icon: "settings", view: Settings },
} as const;

export type PageName = keyof typeof PAGES;

// Kept while the window is closed to the tray.
const page = signal<PageName>("hosts");

function Destination(props: { name: PageName }) {
  const { title, icon } = PAGES[props.name];
  const count = () => (props.name === "approvals" ? approvals().length : 0);
  return (
    <Tab
      selected={page() === props.name}
      onPress={() => page.set(props.name)}
      class={`group h-8 flex-row items-center gap-2.5 rounded-(--radius) px-2.5 transition-colors duration-[120ms] hover:bg-accent/60 active:bg-accent-active ${focusRing}`}
    >
      <Icon name={icon as IconName} tone={page() === props.name ? "primary" : "muted"} />
      <Text class="flex-1 text-sm text-sidebar-foreground group-selected:font-medium">{title}</Text>
      <If when={count()}>
        <Text class="text-xs font-semibold text-warning tabular-nums">{String(count())}</Text>
      </If>
    </Tab>
  );
}

function Sidebar() {
  const lock = action(() => call("vault.lock", {}));
  return (
    <View class="w-48 border-r border-border bg-sidebar">
      <TitleBar class="h-12">
        <Text class="px-5 text-sm font-semibold text-sidebar-foreground">SSH Helper</Text>
      </TitleBar>
      <Tabs
        orientation="vertical"
        accessibilityLabel="导航"
        class="flex-1 gap-0.5 px-2.5"
        indicatorClass="inset-x-2.5 rounded-(--radius) border border-border bg-sidebar-selected"
      >
        <Each of={Object.keys(PAGES) as PageName[]}>{(name) => <Destination name={name()} />}</Each>
      </Tabs>
      <View class="gap-3 p-2.5">
        <View class="flex-row items-center gap-2 px-2.5">
          <Dot tone={server()?.running ? "success" : "destructive"} />
          <Text class="flex-1 text-xs text-muted-foreground">
            {server()?.running ? `服务运行中 ${server()?.port}` : "服务没有运行"}
          </Text>
        </View>
        <If when={update()}>
          {(next) => (
            <Button icon="download" onPress={() => updateShown.set(true)}>
              {`更新到 ${next().version}…`}
            </Button>
          )}
        </If>
        <View class="flex-row items-center gap-1.5">
          <Button icon="lock" class="flex-1" onPress={lock.start} loading={lock.busy()}>
            锁定
          </Button>
          <SchemeButton />
        </View>
      </View>
    </View>
  );
}

export function Shell() {
  return (
    <View class="min-h-0 flex-1 flex-row bg-background">
      <Sidebar />
      <View class="min-h-0 min-w-0 flex-1">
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
