/** A length of time in the largest unit that fits. */
export const span = (minutes: number) => (minutes < 60 ? `${minutes} 分钟` : `${minutes / 60} 小时`);

const two = (value: number) => String(value).padStart(2, "0");

export const day = (at: number) => {
  const date = new Date(at);
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
};

/** The time of day, after the date when that is not today. */
export function clock(at: number, seconds = false) {
  const date = new Date(at);
  const time = `${two(date.getHours())}:${two(date.getMinutes())}${seconds ? `:${two(date.getSeconds())}` : ""}`;
  return day(at) === day(Date.now()) ? time : `${day(at).slice(5)} ${time}`;
}

export const took = (ms: number) => (ms < 1000 ? `${ms} 毫秒` : `${(ms / 1000).toFixed(1)} 秒`);

const KINDS: Record<string, string> = { "ssh-ed25519": "Ed25519", "ssh-rsa": "RSA", "ssh-dss": "DSA" };
/** A key's type as people call it. */
export const keyKind = (type: string) => KINDS[type] ?? type.replace(/^ecdsa-sha2-nistp/, "ECDSA P-");

/** What `user@host:port` or an ssh command says; null when it is only an address, or says more than a host has. */
export function sshTarget(text: string): { host: string; user?: string; port?: number } | null {
  const words = text.trim().split(/\s+/);
  const command = words[0] === "ssh" && words.length > 1;
  if (command) words.shift();
  let user: string | undefined;
  let port: number | undefined;
  let place: string | undefined;
  while (words.length) {
    const word = words.shift()!;
    if (word === "-p") port = Number(words.shift());
    else if (word === "-l") user = words.shift();
    else if (place === undefined && !word.startsWith("-")) place = word;
    else return null;
  }
  const parts = /^(?:ssh:\/\/)?(?:([^@\s]+)@)?(\[[^\]]+\]|[^:\s]+)(?::(\d+))?\/?$/.exec(place ?? "");
  if (!parts || (port !== undefined && !(port >= 1 && port <= 65535))) return null;
  user = parts[1] ?? user;
  port = parts[3] ? Number(parts[3]) : port;
  if (!command && user === undefined && port === undefined) return null;
  return { host: parts[2].replace(/^\[|\]$/g, ""), user, port };
}
