//! Pure domain logic. No I/O, no unsafe, no platform dependencies.

pub mod chord;
pub mod command;
pub mod document;
pub mod error;
pub mod settings;

pub use chord::{Chord, ChordId, KeyCode, Modifiers};
pub use command::{
    Capability, CapabilitySet, CommandCategory, CommandId, CommandRegistry, CommandSpec,
    Permission, PermissionSet, RiskLevel,
};
pub use document::{
    AffectedRange, Alignment, CaptionPosition, CaptionSpec, ContextField, ContextReadOptions,
    CursorInfo, DocumentContext, DocumentInfo, DocumentOp, ExecutionResult, FieldScope, FontSpec,
    ListKind, NumberingPlan, OpOutcome, ParagraphSpec, SectionKind, SelectionInfo, SelectionKind,
    Severity, Target, ValidationIssue, ValidationReport,
};
pub use error::{new_trace_id, ErrorClass, ErrorInfo, Result, WShortError};
pub use settings::{
    ConfigDiff, ExportOutcome, ImportOutcome, ImportValidation, Preset, PresetBinding,
    ShortcutBinding, ShortcutConflictInfo, SubscriptionId,
};
