import { mount } from "nsh";
import { startCore } from "./src/core/link";
import { restoreScheme } from "./src/core/scheme";
import { start } from "./src/core/store";
import { App } from "./src/App";

start(startCore);
await restoreScheme();
mount(App);
