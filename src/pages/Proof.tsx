// Who is asking: the master password, or the PIN when there is one that works.
import { signal, View } from "nsh";
import { codeOf, pinDigits, reason } from "../core/store";
import type { Proof } from "../core/types";
import { Button, Digits, Field } from "../ui";

/** Whether it is the password or the PIN that was wrong. */
export const isRefusal = (failure: unknown) => ["bad_password", "bad_pin", "pin_off"].includes(codeOf(failure));

export function createProof() {
  const text = signal("");
  const error = signal<string | null>(null);
  const refused = signal(0);
  // The PIN may stop working while it is shown: then the password's field takes its place.
  const byPassword = signal(false);
  const digits = () => (byPassword() ? null : pinDigits());
  return {
    text,
    error,
    refused,
    digits,
    swap() {
      byPassword.update((on) => !on);
      text.set("");
      error.set(null);
    },
    edit(value: string) {
      text.set(value);
      error.set(null);
    },
    /** What was typed; null, with a word about it, when that is not enough. */
    read(): Proof | null {
      const length = digits();
      if (text().length < (length ?? 1)) {
        error.set(length ? "请输入 PIN" : "请输入主密码");
        return null;
      }
      return length ? { pin: text() } : { password: text() };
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
  /** The PIN's last digit submits. */
  eager?: boolean;
}) {
  const { proof } = props;
  return (
    <View class="gap-2">
      <If when={proof.digits()} else={
        <Field
          label="主密码"
          masked
          autoFocus={props.autoFocus}
          value={proof.text()}
          onChange={proof.edit}
          error={proof.error()}
          refused={proof.refused()}
          onSubmit={props.onSubmit}
        />
      }>
        {(length) => (
          <Digits
            label={props.pinLabel ?? "PIN"}
            length={length()}
            autoFocus={props.autoFocus}
            value={proof.text()}
            onChange={proof.edit}
            onComplete={() => props.eager && props.onSubmit()}
            error={proof.error()}
            refused={proof.refused()}
          />
        )}
      </If>
      <If when={pinDigits()}>
        <Button variant="ghost" size="sm" class="-ml-2.5 self-start" onPress={proof.swap}>
          {proof.digits() ? "改用主密码" : "改用 PIN"}
        </Button>
      </If>
    </View>
  );
}
