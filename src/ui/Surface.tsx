// The shapes pages are made of.
import type { JSX } from "nsh";
import { cleanup, Clipboard, createMotion, Image, Scroll, signal, Text, View } from "nsh";
import { Button as Base, TitleBar, Tooltip } from "nsh/base";
import brand from "../../icon.svg";
import { isDark, switchScheme } from "../core/scheme";
import { IconButton } from "./Button";
import { Icon, type IconName, type Tone } from "./Icon";
import { Spinner } from "./Spinner";
import { focusRing, tooltip } from "./tokens";

/** The app's own icon. */
export function Brand(props: { size?: "sm" | "lg" }) {
  return <Image src={brand} class={props.size === "lg" ? "size-12" : "size-5"} accessible={false} />;
}

/** In the bottom left corner: a moon while it is light, a sun while it is dark. */
export function SchemeButton() {
  return <IconButton icon={isDark() ? "sun" : "moon"} label={isDark() ? "切换到浅色" : "切换到深色"} onPress={() => void switchScheme()} />;
}

/** A page without a list: its title in the window's top row, its content scrolling under it. */
export function Page(props: { title: string; children: JSX.Element }) {
  return (
    <View class="min-h-0 flex-1">
      <TitleBar class="h-12">
        <Text role="header" class="px-6 text-lg font-semibold text-foreground">
          {props.title}
        </Text>
      </TitleBar>
      <Scroll class="min-h-0 flex-1" contentClass="px-6 pt-3 pb-10" fadingEdgeLength={{ start: 12 }}>
        <View class="w-full max-w-3xl gap-7">{props.children}</View>
      </Scroll>
    </View>
  );
}

/** Rows that belong together: a quiet fill, no frame. */
export function Card(props: { children: JSX.Element }) {
  return <View class="overflow-hidden rounded-lg bg-card">{props.children}</View>;
}

export function Section(props: { title: string; help?: string; action?: JSX.Element; children: JSX.Element }) {
  return (
    <View class="gap-2.5">
      <View class="flex-row items-end gap-4">
        <View class="min-w-0 flex-1 gap-0.5">
          <Text role="header" class="text-sm font-semibold text-foreground">
            {props.title}
          </Text>
          <If when={props.help}>
            <Text class="text-xs text-muted-foreground">{props.help}</Text>
          </If>
        </View>
        {props.action}
      </View>
      {props.children}
    </View>
  );
}

/** One thing known about what is shown: its name, then the value. */
export function Fact(props: { label: string; children: JSX.Element }) {
  return (
    <View class="min-h-11 flex-row items-center gap-4 border-t border-border px-4 py-1.5 first:border-t-0">
      <Text class="w-20 text-sm text-muted-foreground">{props.label}</Text>
      <View class="min-w-0 flex-1 flex-row flex-wrap items-center gap-x-2 gap-y-1">{props.children}</View>
    </View>
  );
}

/** A value to read, or to copy by hand. */
export function Value(props: { children: string; mono?: boolean }) {
  return <Text class={`min-w-0 shrink select-text text-foreground ${props.mono ? "font-mono text-xs" : "text-sm"}`}>{props.children}</Text>;
}

/** The name of something shown elsewhere; goes there. */
export function Link(props: { children: string; onPress: () => void }) {
  return (
    <Base
      onPress={props.onPress}
      class={`group -mx-1.5 min-h-7 min-w-0 shrink flex-row items-center gap-0.5 rounded-sm px-1.5 transition-colors duration-[120ms] hover:bg-accent active:bg-accent-active ${focusRing}`}
    >
      <Text class="min-w-0 shrink truncate text-sm font-medium text-primary">{props.children}</Text>
      <Icon name="chevronRight" tone="primary" size="sm" />
    </Base>
  );
}

/** One line of a card: what it is, then its control. */
export function Row(props: { title: string; help?: string; error?: string | null; children: JSX.Element }) {
  return (
    <View class="min-h-12 flex-row items-center gap-4 border-t border-border px-4 py-2.5 first:border-t-0">
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        <If when={props.error || props.help}>
          <Text class={`text-xs ${props.error ? "text-destructive" : "text-muted-foreground"}`}>{props.error || props.help}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}

/** In place of a page that has nothing yet. */
export function Empty(props: { icon: IconName; title: string; help: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 items-center justify-center gap-5 px-6 pb-12">
      <View class="size-16 items-center justify-center rounded-xl bg-selected">
        <Icon name={props.icon} tone="primary" size="lg" />
      </View>
      <View class="max-w-96 items-center gap-1">
        <Text role="header" class="text-lg font-semibold text-foreground">{props.title}</Text>
        <Text class="text-center text-sm text-muted-foreground">{props.help}</Text>
      </View>
      <View class="flex-row gap-2">{props.children}</View>
    </View>
  );
}

export function Badge(props: { children: string }) {
  return (
    <View class="rounded-xs bg-selected px-1.5 py-px">
      <Text class="text-xs font-medium text-primary">{props.children}</Text>
    </View>
  );
}

/** Something to know before going on. */
export function Notice(props: { tone: "warning" | "destructive"; children: JSX.Element }) {
  return (
    <View
      class={`flex-row items-start gap-3 rounded-lg px-4 py-3 ${
        props.tone === "warning" ? "bg-warning-surface" : "bg-destructive-surface"
      }`}
    >
      <View class="h-5 justify-center">
        <Icon name="warning" tone={props.tone} />
      </View>
      <View class="min-w-0 flex-1 gap-2">{props.children}</View>
    </View>
  );
}

const DOT: Record<string, string> = {
  muted: "bg-input",
  success: "bg-success-fill",
  warning: "bg-warning-fill",
  destructive: "bg-destructive",
};

export function Dot(props: { tone: DotTone }) {
  return <View class={`size-2 rounded-full transition-colors duration-[160ms] ${DOT[props.tone]}`} accessible={false} />;
}

export type DotTone = "muted" | "success" | "warning" | "destructive";

/** A small sign in a list's row: an icon or a dot that names itself under the pointer. The row's `about` says it too. */
export function Mark(props: { label: string; children: JSX.Element }) {
  return (
    <View
      class="h-5 min-w-3.5 shrink-0 flex-row items-center justify-center gap-1"
      accessibilityLabel={props.label}
      tooltip={
        <Tooltip offset={6} {...tooltip}>
          <Text class="text-xs text-background">{props.label}</Text>
        </Tooltip>
      }
    >
      {props.children}
    </View>
  );
}

/** A state in a word, with its color beside it. */
export function Status(props: { tone: DotTone; children: string }) {
  return (
    <View class="flex-row items-center gap-1.5">
      <Dot tone={props.tone} />
      <Text class="text-sm text-muted-foreground">{props.children}</Text>
    </View>
  );
}

const PILL: Record<DotTone, [string, string]> = {
  muted: ["bg-muted", "text-muted-foreground"],
  success: ["bg-success-surface", "text-success"],
  warning: ["bg-warning-surface", "text-warning"],
  destructive: ["bg-destructive-surface", "text-destructive"],
};

/** The state of what a page is about, beside its name. */
export function Pill(props: { tone?: DotTone; children: string }) {
  const look = () => PILL[props.tone ?? "muted"];
  return (
    <View class={`shrink-0 rounded-full px-2 py-0.5 transition-colors duration-[160ms] ${look()[0]}`}>
      <Text class={`text-xs font-medium ${look()[1]}`}>{props.children}</Text>
    </View>
  );
}

/** What kind of thing it is, on a square that takes the color of its state. The state is written out too. */
export function Tile(props: { icon: IconName; tone?: DotTone; size?: "md" | "lg"; busy?: boolean }) {
  const tone = () => props.tone ?? "muted";
  const large = () => props.size === "lg";
  return (
    <View
      class={`shrink-0 items-center justify-center transition-colors duration-[160ms] ${PILL[tone()][0]} group-selected:bg-background ${large() ? "size-11 rounded-lg" : "size-8 rounded-(--radius)"}`}
      accessible={false}
    >
      <If when={props.busy} else={<Icon name={props.icon} tone={tone()} size={large() ? "ml" : "md"} />}>
        <Spinner size="sm" />
      </If>
    </View>
  );
}

/** Copies `text()`, and says so for a moment. */
export function CopyButton(props: { label: string; text: () => string | Promise<string>; onTerminal?: boolean }) {
  const copied = signal(false);
  const pop = createMotion();
  let timer: ReturnType<typeof setTimeout> | undefined;
  cleanup(() => clearTimeout(timer));
  const copy = async () => {
    await Clipboard.writeText(await props.text());
    copied.set(true);
    pop.play("zoomIn", { duration: 160 });
    clearTimeout(timer);
    timer = setTimeout(() => copied.set(false), 2000);
  };
  const tone = (): Tone => (props.onTerminal ? (copied() ? "prompt" : "terminal") : copied() ? "success" : "default");
  return (
    <View style={pop.style}>
      <IconButton icon={copied() ? "check" : "copy"} label={copied() ? "已复制" : props.label} tone={tone()} onTerminal={props.onTerminal} onPress={copy} />
    </View>
  );
}

/** Text to read exactly, on a terminal's dark ground, with a button that copies `copy()`. */
export function Code(props: {
  children: string;
  copy?: () => string | Promise<string>;
  label?: string;
  /** It is a command: the app's own `>` stands before it. */
  command?: boolean;
  /** Scrolls when long, for what stands under it to stay in view. */
  short?: boolean;
}) {
  const inset = () => `py-1 pe-2 ${props.command ? "ps-1" : "ps-2"}`;
  const text = () => <Text class="font-mono text-sm text-terminal-foreground select-text">{props.children}</Text>;
  return (
    <View class={`flex-row ${props.short ? "min-h-0 shrink" : ""} items-start gap-1 rounded-lg border border-terminal-border bg-terminal p-2`}>
      <If when={props.command}>
        <View class="h-7 justify-center ps-1">
          <Icon name="chevronRight" tone="prompt" />
        </View>
      </If>
      <If when={props.short} else={<View class={`min-w-0 flex-1 ${inset()}`}>{text()}</View>}>
        <Scroll class="max-h-60 min-h-0 min-w-0 flex-1 shrink" contentClass={inset()}>
          {text()}
        </Scroll>
      </If>
      <If when={props.copy}>{(copy) => <CopyButton label={props.label ?? "复制"} text={copy()} onTerminal />}</If>
    </View>
  );
}
