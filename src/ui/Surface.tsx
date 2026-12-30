// The shapes pages are made of.
import type { JSX } from "nsh";
import { cleanup, Clipboard, createMotion, Scroll, signal, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { isDark, switchScheme } from "../core/scheme";
import { IconButton } from "./Button";
import { Icon, type IconName, type Tone } from "./Icon";

/** The last thing in a window's top row: a moon while it is light, a sun while it is dark. */
export function SchemeButton() {
  return <IconButton icon={isDark() ? "sun" : "moon"} label={isDark() ? "切换到浅色" : "切换到深色"} onPress={() => void switchScheme()} />;
}

/** A page: its title and actions in the window's top row, its content scrolling under them. */
export function Page(props: { title: string; detail?: string; actions?: JSX.Element; children: JSX.Element }) {
  return (
    <View class="min-h-0 flex-1">
      <TitleBar class="h-12">
        <View class="min-w-0 flex-1 flex-row items-center gap-3 pr-2 pl-6">
          <View class="min-w-0 flex-1 flex-row items-baseline gap-2">
            <Text role="header" class="text-lg font-semibold text-foreground">
              {props.title}
            </Text>
            <If when={props.detail}>
              <Text class="min-w-0 flex-1 truncate text-sm text-muted-foreground">{props.detail}</Text>
            </If>
          </View>
          <View class="flex-row gap-2">{props.actions}</View>
          <SchemeButton />
        </View>
      </TitleBar>
      <Scroll class="min-h-0 flex-1" contentClass="gap-6 px-6 pt-3 pb-6" fadingEdgeLength={{ start: 12 }}>
        {props.children}
      </Scroll>
    </View>
  );
}

/** Rows that belong together. */
export function Card(props: { children: JSX.Element }) {
  return <View class="overflow-hidden rounded-lg border border-border bg-card">{props.children}</View>;
}

export function Section(props: { title: string; help?: string; children: JSX.Element }) {
  return (
    <View class="gap-2">
      <View class="gap-0.5">
        <Text role="header" class="text-sm font-semibold text-foreground">
          {props.title}
        </Text>
        <If when={props.help}>
          <Text class="text-xs text-muted-foreground">{props.help}</Text>
        </If>
      </View>
      {props.children}
    </View>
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

export function Empty(props: { icon: IconName; title: string; help: string; children?: JSX.Element }) {
  return (
    <View class="items-center gap-4 rounded-lg border border-dashed border-border px-6 py-12">
      <Icon name={props.icon} tone="muted" size="lg" />
      <View class="max-w-96 items-center gap-1">
        <Text class="text-sm font-medium text-foreground">{props.title}</Text>
        <Text class="text-center text-sm text-muted-foreground">{props.help}</Text>
      </View>
      <View class="flex-row gap-2">{props.children}</View>
    </View>
  );
}

const BADGE: Record<string, string> = { neutral: "text-muted-foreground", warning: "text-warning" };

export function Badge(props: { children: string; tone?: "neutral" | "warning" }) {
  return (
    <View class="rounded-sm border border-border px-1.5 py-px">
      <Text class={`text-xs ${BADGE[props.tone ?? "neutral"]}`}>{props.children}</Text>
    </View>
  );
}

/** Something to know before going on. */
export function Notice(props: { tone: "warning" | "destructive"; children: JSX.Element }) {
  return (
    <View
      class={`flex-row items-start gap-2.5 rounded-(--radius) border px-3 py-2.5 ${
        props.tone === "warning" ? "border-warning/40 bg-warning-surface" : "border-destructive/40 bg-destructive/10"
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
  success: "bg-success",
  warning: "bg-warning",
  destructive: "bg-destructive",
};

export function Dot(props: { tone: "muted" | "success" | "warning" | "destructive" }) {
  return <View class={`size-2 rounded-full transition-colors duration-[160ms] ${DOT[props.tone]}`} accessible={false} />;
}

/** Copies `text()`, and says so for a moment. */
export function CopyButton(props: { label: string; text: () => string | Promise<string> }) {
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
  const tone = (): Tone => (copied() ? "success" : "default");
  return (
    <View style={pop.style}>
      <IconButton icon={copied() ? "check" : "copy"} label={copied() ? "已复制" : props.label} tone={tone()} onPress={copy} />
    </View>
  );
}

/** Text to read exactly, with a button that copies `copy()`. */
export function Code(props: { children: string; copy?: () => string | Promise<string>; label?: string }) {
  return (
    <View class="flex-row items-start gap-2 rounded-(--radius) border border-border bg-muted py-1.5 pr-1.5 pl-3">
      <Text class="min-w-0 flex-1 py-1 font-mono text-xs text-foreground select-text">{props.children}</Text>
      <If when={props.copy}>{(copy) => <CopyButton label={props.label ?? "复制"} text={copy()} />}</If>
    </View>
  );
}
