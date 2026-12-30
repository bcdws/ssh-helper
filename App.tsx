import { mount } from "nsh";
import { startCore } from "./src/core/link";
import { start } from "./src/core/store";
import { App } from "./src/App";

start(startCore);
mount(App);
