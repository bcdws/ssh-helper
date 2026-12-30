// What the core sends: see core/src/service.rs.

export type AuthKind = "key" | "agent" | "password";
export type ApprovalMode = "ask" | "password" | "off";

export interface Host {
  id: string;
  alias: string;
  host: string;
  port: number;
  user: string;
  auth: AuthKind;
  keyId: string | null;
  jumpId: string | null;
  remark: string;
  hidden: boolean;
  /** The trusted host key's fingerprint. */
  hostKey: string | null;
  hasPassword: boolean;
  state: "idle" | "connecting" | "ready" | "down";
  /** Commands running now. */
  running: number;
  error: string | null;
  /** A host key that is not the trusted one, with whose it is (a jump host's, maybe). */
  offered: { alias: string; fingerprint: string; expected: string[] } | null;
}

export interface Key {
  id: string;
  name: string;
  type: string;
  fingerprint: string;
  publicKey: string;
  createdAt: number;
  /** Aliases of the hosts using it. */
  usedBy: string[];
  /** What its file was called, when known. */
  file: string | null;
  /** Git servers it is for. */
  sites: string[];
}

export interface Approval {
  id: number;
  at: number;
  /** The client still waits; else the answer counts for its next identical call. */
  waiting: boolean;
  kind: "unlock" | "operation";
  client: string;
  alias: string;
  tool: string;
  text: string;
  note: string;
  /** `text` holds characters that hide or reorder what is read, spelled out in it. */
  suspicious: boolean;
}

export interface Activity {
  id: number;
  at: number;
  client: string;
  alias: string;
  tool: string;
  text: string;
  /** `waiting`, `running`, `ok`, `failed`, or an error code. */
  state: string;
  detail: string;
  durationMs: number | null;
}

export interface Settings {
  approval: ApprovalMode;
  /** 0: never. */
  autoLockMinutes: number;
}

export interface CoreState {
  vault: "missing" | "locked" | "open" | "corrupt";
  server: { port: number; running: boolean; error: string | null; clients: string[] };
  approvals: Approval[];
  hosts: Host[];
  keys: Key[];
  settings: Settings | null;
  activity: Activity[];
}

export interface HostForm {
  id?: string;
  alias: string;
  host: string;
  port: number;
  user: string;
  auth: AuthKind;
  keyId: string | null;
  jumpId: string | null;
  remark: string;
  hidden: boolean;
  /** Left out: the saved one stays. */
  password?: string;
}

export interface Found {
  index: number;
  source: string;
  alias: string;
  host: string;
  port: number;
  user: string;
  jump: string | null;
  /** A git server: only its key is of use. */
  site: boolean;
  exists: boolean;
}

/** What installing a key would do. */
export interface InstallPlan {
  /** The same key is there already. */
  installed: boolean;
  /** What the SSH config gets at its end. */
  config: string;
  /** Sites the config has with another key. */
  kept: string[];
}

export interface InstallOrder {
  id: string;
  place: number;
  file: string;
  sites: string;
}

/** The core's requests: parameters, then the result. */
export interface Methods {
  "vault.create": [{ password: string }, object];
  "vault.unlock": [{ password: string }, object];
  "vault.lock": [object, object];
  "vault.changePassword": [{ current: string; next: string }, object];
  "host.save": [HostForm, { id: string }];
  "host.delete": [{ id: string }, object];
  "host.test": [{ id: string }, { ms: number }];
  "host.disconnect": [{ id: string }, object];
  "host.trust": [{ id: string; fingerprint: string }, object];
  "key.import": [{ name: string; text?: string; path?: string; passphrase?: string; sites?: string }, { id: string }];
  "key.generate": [{ name: string }, { id: string }];
  "key.delete": [{ id: string }, object];
  "key.places": [object, { index: number; source: string }[]];
  "key.plan": [InstallOrder, InstallPlan];
  "key.install": [InstallOrder & { config: string; password: string }, object];
  "backup.save": [{ path: string }, object];
  "backup.restore": [{ path: string; password: string }, { kept: string | null }];
  "import.scan": [object, Found[]];
  "import.apply": [{ items: number[] }, { added: number; keys: number; warnings: string[] }];
  "approval.answer": [{ id: number; approve: boolean; password?: string; minutes?: number }, object];
  "activity.clear": [object, object];
  "settings.save": [{ approval?: ApprovalMode; autoLockMinutes?: number; password?: string }, object];
  "server.port": [{ port: number }, object];
  "server.restart": [object, object];
  "token.get": [object, { token: string }];
  "token.reset": [object, object];
}
