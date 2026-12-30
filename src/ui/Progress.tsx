import { Progress as Base } from "nsh/base";

/** How far a task is, from 0 to 1. */
export function Progress(props: { label: string; value: number }) {
  return (
    <Base
      value={props.value * 100}
      accessibilityLabel={props.label}
      trackClass="h-1.5 overflow-hidden rounded-full bg-muted"
      indicatorClass="h-full rounded-full bg-primary"
    />
  );
}
