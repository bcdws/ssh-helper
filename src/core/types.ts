// What the core sends: see core/src/service.rs.

export type AuthKind = "key" | "agent" | "password";
export type ApprovalMode = "ask" | "password" | "off";
export type NewKeyKind = "ed25519" | "rsa4096" | "ecdsa256" | "rsa2048";
/** The master password, or the PIN: enough for all but a backup and another master password. */
export type Proof = { password: string } | { pin: string };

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
  /** How long "do not ask again" lasts. */
  grantMinutes: number;
  /** 0: never. */
  autoLockMinutes: number;
}

export interface CoreState {
  vault: "missing" | "locked" | "open" | "corrupt";
  server: { port: number; running: boolean; error: string | null; clients: string[] };
  approvals: Approval[];
  /** How many digits the PIN has; null while only the master password works. */
  pinDigits: number | null;
  /** A PIN is set, though it may not work now. */
  pinSet: boolean;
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

/** A file on this computer that holds a saved key. */
export interface KeyFile {
  source: string;
  path: string;
  /** Hosts of the SSH config that log in with it. */
  users: string[];
}

export interface Found {
  index: number;
  /** Where it was found, and its name; a key that several places name has them all, joined with "、". */
  source: string;
  alias: string;
  host: string;
  port: number;
  user: string;
  jump: string | null;
  /** A git server: only its key is of use. */
  site: boolean;
  /** Nothing to import: a host of that name, or that key for those sites, is saved. */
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
  "vault.unlock": [Proof, object];
  "vault.lock": [object, object];
  "vault.changePassword": [{ current: string; next: string }, object];
  /** `current` is the PIN there is, in place of the password. */
  "vault.setPin": [{ pin: string } & ({ password: string } | { current: string }), object];
  "vault.clearPin": [object, object];
  "host.save": [HostForm, { id: string }];
  /** With `files`, deletes the key files last shown by `key.files` too; `left` are those it could not. */
  "host.delete": [{ id: string; files: boolean }, { left: string[] }];
  /** Whether the AI can see and use it. */
  "host.hide": [{ id: string; hidden: boolean }, object];
  "host.test": [{ id: string }, { ms: number }];
  "host.disconnect": [{ id: string }, object];
  "host.trust": [{ id: string; fingerprint: string }, object];
  "key.import": [{ name: string; text?: string; path?: string; passphrase?: string; sites?: string }, { id: string }];
  "key.generate": [{ name: string; kind: NewKeyKind }, { id: string }];
  "key.delete": [{ id: string; files: boolean }, { left: string[] }];
  "key.files": [{ id: string }, KeyFile[]];
  "key.places": [object, { index: number; source: string }[]];
  "key.plan": [InstallOrder, InstallPlan];
  "key.install": [InstallOrder & { config: string } & Proof, object];
  "backup.keys": [object, { first: string; second: string }];
  "backup.save": [{ path: string; first: string; second: string; password: string }, object];
  /** Whether it opens with two keys; else with a master password. */
  "backup.look": [{ path: string }, { keys: boolean }];
  "backup.restore": [{ path: string } & ({ first: string; second: string } | { password: string }), { kept: string | null }];
  "import.scan": [object, Found[]];
  "import.apply": [{ items: number[] }, { added: number; keys: number; warnings: string[] }];
  "approval.answer": [{ id: number; approve: boolean; remember?: boolean } & Partial<{ password: string; pin: string }>, object];
  "activity.clear": [object, object];
  "settings.save": [{ approval?: ApprovalMode; grantMinutes?: number; autoLockMinutes?: number } & Partial<{ password: string; pin: string }>, object];
  "server.port": [{ port: number }, object];
  "server.restart": [object, object];
  "token.get": [object, { token: string }];
  "token.reset": [object, object];
}
