//! Typed document methods: the wire table and the param parser.
//!
//! `command.execute` and the typed `document.*` methods share this table, so a
//! new operation is added in one place (ADR-0018).

use serde_json::{Map, Value};

use wshort_domain::{Capability, DocumentOp, Permission, Result, WShortError};

/// Descriptor for a typed document method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentMethod {
    /// Wire name, e.g. `document.applyStyle`.
    pub name: &'static str,
    /// Internally tagged `DocumentOp` variant name.
    pub op_tag: &'static str,
    /// Permission the caller must hold.
    pub permission: Permission,
    /// Host feature that must exist.
    pub capability: Capability,
}

/// Every mutating `document.*` method in `docs/API_SPECIFICATION.md` section 5.
pub const DOCUMENT_METHODS: &[DocumentMethod] = &[
    DocumentMethod {
        name: "document.applyStyle",
        op_tag: "applyStyle",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentApplyStyle,
    },
    DocumentMethod {
        name: "document.setFont",
        op_tag: "setFont",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentApplyStyle,
    },
    DocumentMethod {
        name: "document.setParagraph",
        op_tag: "setParagraph",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentApplyStyle,
    },
    DocumentMethod {
        name: "document.insertCaption",
        op_tag: "insertCaption",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentCaptionInsert,
    },
    DocumentMethod {
        name: "document.insertList",
        op_tag: "insertList",
        permission: Permission::DocumentStructure,
        capability: Capability::DocumentListInsert,
    },
    DocumentMethod {
        name: "document.updateFields",
        op_tag: "updateFields",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentFieldUpdateAll,
    },
    DocumentMethod {
        name: "document.numbering.apply",
        op_tag: "applyNumbering",
        permission: Permission::DocumentStructure,
        capability: Capability::DocumentPageNumberingConfigure,
    },
    DocumentMethod {
        name: "document.section.insert",
        op_tag: "insertSection",
        permission: Permission::DocumentStructure,
        capability: Capability::DocumentSectionManage,
    },
    DocumentMethod {
        name: "document.bibliography.format",
        op_tag: "formatBibliography",
        permission: Permission::DocumentWrite,
        capability: Capability::DocumentBibliographyFormat,
    },
];

/// Look up a typed method by wire name.
#[must_use]
pub fn descriptor(name: &str) -> Option<DocumentMethod> {
    DOCUMENT_METHODS
        .iter()
        .copied()
        .find(|method| method.name == name)
}

/// Parse params for `name` into the closed `DocumentOp` enum.
///
/// The tag is injected here, so callers never send it. Unknown fields are
/// rejected by the nested specs.
pub fn parse_params(name: &str, params: Value) -> Result<DocumentOp> {
    let method = descriptor(name).ok_or_else(|| WShortError::MethodNotFound {
        method: name.to_owned(),
    })?;

    let mut object = match params {
        Value::Object(object) => object,
        Value::Null => Map::new(),
        _ => {
            return Err(WShortError::InvalidParams {
                method: name.to_owned(),
                detail: "params must be a JSON object".to_owned(),
            })
        }
    };
    object.insert("op".to_owned(), Value::String(method.op_tag.to_owned()));

    serde_json::from_value(Value::Object(object)).map_err(|error| WShortError::InvalidParams {
        method: name.to_owned(),
        detail: error.to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_every_declared_method() {
        for method in DOCUMENT_METHODS {
            assert_eq!(descriptor(method.name).unwrap().op_tag, method.op_tag);
            // Every declared method has at least one required field.
            assert!(parse_params(method.name, json!({})).is_err());
        }

        let op = parse_params(
            "document.applyStyle",
            json!({ "target": { "kind": "selection" }, "style": "Heading 1" }),
        )
        .unwrap();
        assert!(matches!(op, DocumentOp::ApplyStyle { .. }));
    }

    #[test]
    fn rejects_unknown_method() {
        let error = parse_params("document.nope", json!({})).unwrap_err();
        assert_eq!(error.code(), "WSH-SYS-0804");
    }

    #[test]
    fn rejects_non_object_params() {
        let error = parse_params("document.applyStyle", json!([1, 2])).unwrap_err();
        assert_eq!(error.code(), "WSH-SYS-0803");
    }

    #[test]
    fn rejects_unknown_field() {
        let error = parse_params(
            "document.applyStyle",
            json!({ "target": { "kind": "selection" }, "style": "x", "extra": 1 }),
        )
        .unwrap_err();
        assert_eq!(error.code(), "WSH-SYS-0803");
    }

    #[test]
    fn every_method_has_a_unique_wire_name() {
        let mut names: Vec<&str> = DOCUMENT_METHODS.iter().map(|m| m.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), DOCUMENT_METHODS.len());
    }
}
