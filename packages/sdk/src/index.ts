/// <reference path="./wshort-api.d.ts" />

/**
 * WShort SDK — type-only contract.
 *
 * Runtime implementation lives in the host-provided `wshort:api` module.
 * This package must not export runtime values (ADR-0017).
 */

export type Permission =
  | "document.read"
  | "document.write"
  | "document.structure"
  | "settings"
  | "plugin.manage";

export type Capability =
  | "document.readContext"
  | "document.applyStyle"
  | "document.caption.insert"
  | "document.list.insert"
  | "document.field.updateAll"
  | "document.pageNumbering.configure"
  | "document.section.manage"
  | "document.bibliography.format"
  | "shortcut.register"
  | "plugin.manage";

export type ErrorClass =
  | "transient"
  | "retryable_later"
  | "recoverable"
  | "configuration"
  | "fatal"
  | "bug";

export interface WShortErrorShape {
  readonly name: "WShortError";
  readonly code: string;
  readonly class: ErrorClass;
  readonly retryable: boolean;
  readonly message: string;
  readonly traceId: string;
}

export interface AffectedRange {
  start: number;
  end: number;
}

export interface ExecutionResult {
  ok: boolean;
  method: string;
  traceId: string;
  durationMs: number;
  affected: AffectedRange | null;
  warnings: string[];
  replayed: boolean;
}

export type SelectionKind = "none" | "insertionPoint" | "text" | "table" | "multiple";

export interface DocumentInfo {
  name: string;
  path: string | null;
  readOnly: boolean;
}

export interface SelectionInfo {
  kind: SelectionKind;
  textPreview: string;
  paragraphIndex: number | null;
}

export interface CursorInfo {
  paragraphIndex: number;
  outlineLevel: number | null;
  style: string | null;
}

export interface DocumentContext {
  generation: number;
  document: DocumentInfo;
  selection: SelectionInfo;
  cursor: CursorInfo | null;
}

export type Target =
  | { kind: "selection" }
  | { kind: "wholeDocument" }
  | { kind: "paragraph"; index: number }
  | { kind: "range"; start: number; end: number };

export interface FontSpec {
  name?: string | null;
  sizePt?: number | null;
  bold?: boolean | null;
  italic?: boolean | null;
  underline?: boolean | null;
}

export type Alignment = "left" | "center" | "right" | "justify";

export interface ParagraphSpec {
  alignment?: Alignment | null;
  firstLineIndentPt?: number | null;
  lineSpacing?: number | null;
  spaceBeforePt?: number | null;
  spaceAfterPt?: number | null;
}

export type CaptionPosition = "above" | "below";

export interface CaptionSpec {
  label: string;
  text?: string | null;
  position?: CaptionPosition | null;
}

export type ListKind = "bullet" | "numbered" | "multilevel";
export type FieldScope = "all" | "body" | "headers" | "footers" | "selection";
export type SectionKind = "nextPage" | "continuous" | "evenPage" | "oddPage";

export interface NumberingPlan {
  scheme: string;
  startAt: number;
  restartEachSection: boolean;
}

export interface Binding {
  id: string;
  chord: { chord: string } | { sequence: string[] };
  command: string;
  params?: unknown;
  scope: "global" | "application" | "document";
  source: "builtin" | "preset" | "user" | "plugin";
  allowRepeat: boolean;
  enabled: boolean;
  requiresDocument: boolean;
  pluginId?: string;
}

export interface CommandSpec {
  id: string;
  title: string;
  category: "format" | "insert" | "reference" | "layout" | "plugin" | "system";
  description: string;
  permission: Permission;
  capability: Capability | null;
  argsSchema: unknown | null;
  undoLabel: string;
  risk: "low" | "medium" | "high";
  idempotent: boolean;
}

export interface ValidationIssue {
  path: string;
  message: string;
  severity: "error" | "warning" | "info";
}

export interface ValidationReport {
  ok: boolean;
  issues: ValidationIssue[];
}

export type WShortEvent =
  | { type: "contextChanged"; generation: number }
  | { type: "commandExecuted"; result: ExecutionResult }
  | { type: "pluginStateChanged"; pluginId: string; state: string };

export interface WordApi {
  context(opts?: { fields?: string[]; maxPreviewBytes?: number }): Promise<DocumentContext>;
  setStyle(style: string, target?: Target): Promise<ExecutionResult>;
  setFont(font: FontSpec, target?: Target): Promise<ExecutionResult>;
  setParagraph(paragraph: ParagraphSpec, target?: Target): Promise<ExecutionResult>;
  insertCaption(caption: CaptionSpec, target?: Target): Promise<ExecutionResult>;
  insertList(kind: ListKind, at?: Target): Promise<ExecutionResult>;
  updateFields(scope?: FieldScope): Promise<ExecutionResult>;
  applyNumbering(plan: NumberingPlan): Promise<ExecutionResult>;
  insertSection(kind: SectionKind, at?: Target): Promise<ExecutionResult>;
}

export interface ShortcutsApi {
  list(): Promise<Binding[]>;
  set(binding: Binding): Promise<{ binding: Binding; conflicts: unknown[] }>;
}

export interface CommandsApi {
  list(): Promise<CommandSpec[]>;
  execute(id: string, params?: unknown): Promise<ExecutionResult>;
}

export interface ConfigApi {
  get(): Promise<unknown>;
  set(patch: unknown): Promise<unknown>;
}

export interface WShortApi {
  readonly word: WordApi;
  readonly shortcuts: ShortcutsApi;
  readonly commands: CommandsApi;
  readonly config: ConfigApi;
  on(event: WShortEvent["type"], cb: (e: WShortEvent) => void): () => void;
}
