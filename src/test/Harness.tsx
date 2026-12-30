// The app on the stand-in core, from the state the test left in storage.
import { mount, Storage } from "nsh";
import { App } from "../App";
import { files } from "../core/files";
import { start } from "../core/store";
import { fakeCore } from "./core";

files.open = async () => "D:\\usb\\id_github";
files.save = async ({ fileName }) => `D:\\usb\\${fileName}`;
const initial = await Storage.getItem("core");
start(fakeCore(initial ? JSON.parse(initial) : {}));
mount(App);
