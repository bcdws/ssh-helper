// The one icon family: Lucide 0.468 (ISC), tinted from the theme.
import { Image } from "nsh";
import activity from "./icons/activity.svg";
import transfer from "./icons/arrow-up-down.svg";
import check from "./icons/check.svg";
import chevronDown from "./icons/chevron-down.svg";
import chevronRight from "./icons/chevron-right.svg";
import copy from "./icons/copy.svg";
import download from "./icons/download.svg";
import ellipsis from "./icons/ellipsis.svg";
import eye from "./icons/eye.svg";
import eyeOff from "./icons/eye-off.svg";
import key from "./icons/key-round.svg";
import install from "./icons/monitor-down.svg";
import loader from "./icons/loader-circle.svg";
import lock from "./icons/lock.svg";
import minus from "./icons/minus.svg";
import moon from "./icons/moon.svg";
import pencil from "./icons/pencil.svg";
import plug from "./icons/plug.svg";
import plus from "./icons/plus.svg";
import search from "./icons/search.svg";
import server from "./icons/server.svg";
import settings from "./icons/settings.svg";
import shield from "./icons/shield-check.svg";
import sun from "./icons/sun.svg";
import terminal from "./icons/terminal.svg";
import trash from "./icons/trash-2.svg";
import warning from "./icons/triangle-alert.svg";
import x from "./icons/x.svg";

const ICONS = {
  activity, check, chevronDown, chevronRight, copy, download, ellipsis, eye, eyeOff, install, key, loader,
  lock, minus, moon, pencil, plug, plus, search, server, settings, shield, sun, terminal, transfer, trash, warning, x,
};

export type IconName = keyof typeof ICONS;

const TONES = {
  default: "tint-foreground",
  muted: "tint-muted-foreground",
  primary: "tint-primary",
  onPrimary: "tint-primary-foreground",
  onDestructive: "tint-destructive-foreground",
  success: "tint-success",
  warning: "tint-warning",
  destructive: "tint-destructive",
  terminal: "tint-terminal-muted",
  prompt: "tint-terminal-prompt",
};

export type Tone = keyof typeof TONES;

export function Icon(props: { name: IconName; tone?: Tone; size?: "sm" | "md" | "ml" | "lg" }) {
  const size = () => ({ sm: "size-3.5", md: "size-4", ml: "size-5", lg: "size-6" })[props.size ?? "md"];
  return <Image src={ICONS[props.name]} class={`${size()} ${TONES[props.tone ?? "default"]}`} accessible={false} />;
}
