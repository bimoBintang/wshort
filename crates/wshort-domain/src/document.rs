//! Document operations, context, and execution results.
//!
//! `DocumentOp` is the closed command-pattern enum described in
//! `docs/ARCHITECTURE.md` section 2: one point for validation, audit, and
//! permission checks. The Word adapters translate it; the core validates it.

use serde::{Deserialize, Serialize};

/// Where an operation applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Selection,
    WholeDocument,
    Paragraph { index: u32 },
    Range { start: u32, end: u32 },
}

/// Font attributes for `document.setFont`. `None` means "leave unchanged".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontSpec {
    pub name: Option<String>,
    pub size_pt: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
}

/// Alignment values accepted by `document.setParagraph`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alignment {
    Left,
    Center,
    Right,
    Justify,
}

/// Paragraph attributes. `None` means "leave unchanged".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParagraphSpec {
    pub alignment: Option<Alignment>,
    pub first_line_indent_pt: Option<f32>,
    pub line_spacing: Option<f32>,
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
}

/// Caption placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptionPosition {
    Above,
    Below,
}

/// Caption text and placement for `document.insertCaption`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionSpec {
    /// Label such as `Gambar` or `Tabel`; already localized by the caller.
    pub label: String,
    /// Optional manual text; when absent the adapter uses the document locale.
    pub text: Option<String>,
    pub position: Option<CaptionPosition>,
}

/// List style for `document.insertList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    Bullet,
    Numbered,
    Multilevel,
}

/// Scope for `document.updateFields`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldScope {
    All,
    Body,
    Headers,
    Footers,
    Selection,
}

/// Page numbering plan for `document.numbering.apply`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumberingPlan {
    pub scheme: String,
    pub start_at: u32,
    pub restart_each_section: bool,
}

/// Section break kind for `document.section.insert`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
}

/// Closed set of document mutations understood by every adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum DocumentOp {
    ApplyStyle {
        target: Target,
        style: String,
    },
    SetFont {
        target: Target,
        font: FontSpec,
    },
    SetParagraph {
        target: Target,
        paragraph: ParagraphSpec,
    },
    InsertCaption {
        target: Target,
        caption: CaptionSpec,
    },
    InsertList {
        kind: ListKind,
        at: Target,
    },
    UpdateFields {
        scope: FieldScope,
    },
    ApplyNumbering {
        plan: NumberingPlan,
    },
    InsertSection {
        at: Target,
        kind: SectionKind,
    },
    FormatBibliography {
        style: String,
        selector: String,
        #[serde(rename = "dryRun")]
        dry_run: bool,
    },
}

/// Range touched by an operation, in document order (zero-based).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectedRange {
    pub start: u32,
    pub end: u32,
}

/// Adapter-reported outcome of a successful mutation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpOutcome {
    pub affected: Option<AffectedRange>,
    pub warnings: Vec<String>,
}

impl OpOutcome {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }
}

/// Result returned for every mutating method.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionResult {
    pub ok: bool,
    pub method: String,
    pub trace_id: String,
    pub duration_ms: u32,
    pub affected: Option<AffectedRange>,
    pub warnings: Vec<String>,
    /// True when the answer came from the idempotency table, not a new run.
    pub replayed: bool,
}

/// What kind of selection the document currently has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelectionKind {
    None,
    InsertionPoint,
    Text,
    Table,
    Multiple,
}

/// Document identity and editability.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentInfo {
    pub name: String,
    pub path: Option<String>,
    pub read_only: bool,
}

/// Current selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionInfo {
    pub kind: SelectionKind,
    /// Truncated preview; the caller controls the length cap.
    pub text_preview: String,
    pub paragraph_index: Option<u32>,
}

/// Cursor details used by plugins to branch on outline level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorInfo {
    pub paragraph_index: u32,
    pub outline_level: Option<u8>,
    pub style: Option<String>,
}

/// Snapshot returned by `context.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentContext {
    /// Monotonic counter; used by `context.subscribe` reconnect logic.
    pub generation: u32,
    pub document: DocumentInfo,
    pub selection: SelectionInfo,
    pub cursor: Option<CursorInfo>,
}

/// Requested top-level fields for `context.get`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContextField {
    Document,
    Selection,
    Cursor,
}

/// Options for `context.get`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextReadOptions {
    pub fields: Option<Vec<ContextField>>,
    pub max_preview_bytes: usize,
}

impl ContextReadOptions {
    pub const DEFAULT_MAX_PREVIEW_BYTES: usize = 1024;

    #[must_use]
    pub fn normalized(mut self) -> Self {
        if self.max_preview_bytes == 0 {
            self.max_preview_bytes = Self::DEFAULT_MAX_PREVIEW_BYTES;
        }
        self
    }

    #[must_use]
    pub fn includes(&self, field: ContextField) -> bool {
        match &self.fields {
            None => true,
            Some(fields) => fields.contains(&field),
        }
    }
}

/// Severity used by validation reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// One validation finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
    pub severity: Severity,
}

impl ValidationIssue {
    #[must_use]
    pub fn error(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            severity: Severity::Error,
        }
    }
}

/// Result returned by read-only validation methods.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationReport {
    pub valid: bool,
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    #[must_use]
    pub fn new(issues: Vec<ValidationIssue>) -> Self {
        let valid = issues.iter().all(|issue| issue.severity != Severity::Error);
        Self { valid, issues }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn document_op_round_trips_with_tag() {
        let op = DocumentOp::ApplyStyle {
            target: Target::Selection,
            style: "Heading 1".to_owned(),
        };
        let json = serde_json::to_value(&op).unwrap();
        assert_eq!(json["op"], "applyStyle");
        assert_eq!(json["target"]["kind"], "selection");
        let back: DocumentOp = serde_json::from_value(json).unwrap();
        assert_eq!(back, op);
    }

    #[test]
    fn target_range_round_trips() {
        let target = Target::Range { start: 3, end: 9 };
        let json = serde_json::to_value(target).unwrap();
        assert_eq!(json["kind"], "range");
        assert_eq!(json["start"], 3);
    }

    #[test]
    fn execution_result_uses_camel_case_and_nulls() {
        let result = ExecutionResult {
            ok: true,
            method: "document.applyStyle".to_owned(),
            trace_id: "abc".to_owned(),
            duration_ms: 4,
            affected: None,
            warnings: Vec::new(),
            replayed: false,
        };
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["traceId"], "abc");
        assert_eq!(json["durationMs"], 4);
        assert!(json.get("affected").is_some_and(serde_json::Value::is_null));
        assert_eq!(json["replayed"], false);
    }

    #[test]
    fn validation_report_is_invalid_when_an_error_exists() {
        let report = ValidationReport::new(vec![ValidationIssue::error("caption", "empty")]);
        assert!(!report.valid);
        let ok = ValidationReport::new(vec![ValidationIssue {
            path: "caption".to_owned(),
            message: "ok".to_owned(),
            severity: Severity::Warning,
        }]);
        assert!(ok.valid);
    }

    #[test]
    fn op_outcome_defaults_to_empty() {
        assert_eq!(OpOutcome::empty(), OpOutcome::default());
    }
}
