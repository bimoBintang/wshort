/** Shortcut binding as returned by shortcut.list. */
export interface Binding {
  id: string;
  chord?: { chord: string } | { sequence: string[] };
  command: string;
  params?: unknown;
  scope?: "global" | "application" | "document";
  source?: "builtin" | "preset" | "user" | "plugin";
  allowRepeat?: boolean;
  enabled?: boolean;
  requiresDocument?: boolean;
  pluginId?: string | null;
}

/** Command spec as returned by command.list. */
export interface CommandSpec {
  id: string;
  title?: string;
  description?: string;
  category?: string;
  paramsSchema?: unknown;
  permission?: string;
  supportsDryRun?: boolean;
  mutatesDocument?: boolean;
  idempotency?: string;
  undoStrategy?: string;
}

/** Preset record as returned by preset.list. */
export interface Preset {
  id: string;
  name: string;
  description?: string | null;
  configPatch?: unknown;
  shortcuts?: unknown[];
  createdAt?: number;
  updatedAt?: number;
}

/** Generic key/value result. */
export type JsonValue = unknown;
