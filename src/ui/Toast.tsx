import { Overlay, signal, Text, View } from "nsh";
import { Toast, type ToastEntry, ToastManager, ToastStack } from "nsh/base";
import { Icon } from "./Icon";

interface Notice {
  kind: "ok" | "error";
  text: string;
}

const manager = new ToastManager();
const shown = signal<ToastEntry[]>([]);
const expanded = signal(false);
let timer: ReturnType<typeof setInterval> | undefined;
let last = 0;

function sync() {
  shown.set(manager.visible(3));
  if (manager.isEmpty()) {
    clearInterval(timer);
    timer = undefined;
  } else if (timer === undefined) {
    timer = setInterval(() => {
      if (manager.advance(expanded()).changed) sync();
    }, 50);
  }
}

function dismiss(id: string) {
  manager.dismiss(id);
  sync();
}

export function notify(kind: Notice["kind"], text: string) {
  manager.push(String(++last), { kind, text }, { timeout: kind === "ok" ? 3000 : 7000 });
  sync();
}

export function Toaster() {
  const newest = () => shown().filter((entry) => entry.status !== "ending").at(-1);
  return (
    // Empty, it would still take the presses meant for what is under it.
    <If when={shown().length}>
      <Overlay class="right-0 bottom-0 p-4">
        <ToastStack
          placement="bottomRight"
          class="w-80"
          onExpandedChange={(event) => expanded.set(event.expanded)}
          onCancel={() => {
            const entry = newest();
            if (entry) dismiss(entry.id);
          }}
        >
          <Each of={shown()} key={(entry) => entry.id}>
            {(entry) => {
              const notice = () => entry().value as unknown as Notice;
              return (
                <Toast
                  role={notice().kind === "error" ? "alert" : "status"}
                  transitionStatus={entry().status}
                  accessibilityLabel={notice().text}
                  onDismissRequest={() => dismiss(entry().id)}
                  class="rounded-lg border border-border bg-popover p-3 shadow-lg transition-all duration-[220ms] ease-out"
                  startingClass="opacity-0 translate-y-4"
                  endingClass="opacity-0"
                >
                  <View class="flex-row items-start gap-2.5">
                    <View class="h-5 justify-center">
                      <Icon name={notice().kind === "ok" ? "check" : "warning"} tone={notice().kind === "ok" ? "success" : "destructive"} />
                    </View>
                    <Text class="flex-1 text-sm text-popover-foreground">{notice().text}</Text>
                  </View>
                </Toast>
              );
            }}
          </Each>
        </ToastStack>
      </Overlay>
    </If>
  );
}
