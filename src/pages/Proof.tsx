// Who is asking: the master password, or the PIN when there is one that works.
import { signal, View } from "nsh";
import { codeOf, pinWorks, reason } from "../core/store";
import type { Proof } from "../core/types";
import { Button, Field } from "../ui";

/** Whether it is the password or the PIN that was wrong. */
export const isRefusal = (failure: unknown) => ["bad_password", "bad_pin", "pin_off"].includes(codeOf(failure));

/** The digits of what was typed. */
export const digitsOf = (text: string) => text.replace(/\D/g, "");

export function createProof() {
  const text = signal("");
  const error = signal<string | null>(null);
  const refused = signal(0);
  // The PIN may stop working while it is shown: then the password's field takes its place.
  const byPassword = signal(false);
  const byPin = () => !byPassword() && pinWorks();
  return {
    text,
    error,
    refused,
    byPin,
    swap() {
      byPassword.update((on) => !on);
      text.set("");
      error.set(null);
    },
    edit(value: string) {
      text.set(byPin() ? digitsOf(value) : value);
      error.set(null);
    },
    /** What was typed; null, with a word about it, when that is not enough. */
    read(): Proof | null {
      if (!text()) {
        error.set(byPin() ? "请输入 PIN" : "请输入主密码");
        return null;
      }
      // True of every PIN: how long this one is stays unsaid, also when it is wrong.
      if (byPin() && text().length < 4) {
        error.set("PIN 至少 4 位数字");
        return null;
      }
      return byPin() ? { pin: text() } : { password: text() };
    },
    refuse(failure: unknown) {
      error.set(reason(failure));
      if (!isRefusal(failure)) return;
      refused.update((times) => times + 1);
      if (codeOf(failure) !== "bad_password") text.set("");
    },
  };
}

export function ProofField(props: {
  proof: ReturnType<typeof createProof>;
  /** What the PIN is called, next to another one. */
  pinLabel?: string;
  autoFocus?: boolean;
  onSubmit: () => void;
}) {
  const { proof } = props;
  return (
    <View class="gap-2">
      {/* Anew for the other one: what shows of a password must not stay shown for a PIN. */}
      <Each of={[proof.byPin()]} key={(byPin) => String(byPin)}>
        {(byPin) => (
          <Field
            label={byPin() ? (props.pinLabel ?? "PIN") : "主密码"}
            masked
            digits={byPin()}
            autoFocus={props.autoFocus}
            value={proof.text()}
            onChange={proof.edit}
            error={proof.error()}
            refused={proof.refused()}
            onSubmit={props.onSubmit}
          />
        )}
      </Each>
      <If when={pinWorks()}>
        <Button variant="ghost" size="sm" class="-ml-2.5 self-start" onPress={proof.swap}>
          {proof.byPin() ? "改用主密码" : "改用 PIN"}
        </Button>
      </If>
    </View>
  );
}
