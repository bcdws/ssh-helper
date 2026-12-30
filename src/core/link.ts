// The core process: one JSON message per line each way over its stdio.
import process from "process";

export interface Link {
  send(line: string): void;
  close(): void;
}

export interface LinkEvents {
  line(line: string): void;
  exit(): void;
}

export type Connect = (events: LinkEvents) => Link;

// The packaged app ships it; `nsh run` has no `asset:` programs and takes it from PATH.
const PROGRAMS = ["asset:/bin/ssh-core.exe", "ssh-core"];

export const startCore: Connect = (events) => {
  let failure: unknown;
  for (const program of PROGRAMS) {
    try {
      const child = process.spawn(program, [], { stdin: "pipe", lines: true });
      child.on("stdout", events.line);
      child.on("stderr", (line) => console.warn(`core: ${line}`));
      child.on("exit", () => events.exit());
      return { send: (line) => child.write(`${line}\n`), close: () => child.end() };
    } catch (error) {
      failure = error;
    }
  }
  throw failure;
};
