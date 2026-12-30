import { createMotion, View } from "nsh";
import { Icon, type Tone } from "./Icon";

export function Spinner(props: { tone?: Tone; size?: "sm" | "md" | "lg" }) {
  const turning = createMotion({ enter: "spin" });
  return (
    <View style={turning.style}>
      <Icon name="loader" tone={props.tone ?? "muted"} size={props.size} />
    </View>
  );
}
