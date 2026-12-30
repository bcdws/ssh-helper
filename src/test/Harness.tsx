// The app on the stand-in core, from the state the test left in storage.
import { mount, Storage } from "nsh";
import { App } from "../App";
import { files } from "../core/files";
import { restoreScheme } from "../core/scheme";
import { start } from "../core/store";
import { updater } from "../core/updates";
import { fakeCore } from "./core";

const picked = await Storage.getItem("file");
files.open = async () => `D:\\usb\\${picked ?? "id_github"}`;
files.save = async ({ fileName }) => `D:\\usb\\${fileName}`;
const next = await Storage.getItem("update");
updater.version = () => "0.3.0";
updater.check = async () => (next ? { version: next, notes: "- 修好了一个问题", url: "https://example.com/", canInstall: true, shell: false } : null);
updater.download = async (onProgress, signal) => {
  for (const part of [0.25, 0.5, 1]) {
    await new Promise((resolve) => setTimeout(resolve, 200));
    if (signal.aborted) throw new Error("aborted");
    onProgress(part);
  }
};
// A real one ends the app here.
updater.install = async () => {
  await new Promise((resolve) => setTimeout(resolve, 200));
  throw new Error("无法写入程序文件");
};
const initial = await Storage.getItem("core");
start(fakeCore(initial ? JSON.parse(initial) : {}));
await restoreScheme();
mount(App);
