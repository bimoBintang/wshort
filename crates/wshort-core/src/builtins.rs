//! Curated builtin commands registered into [`Core`].

use serde_json::json;

use wshort_domain::{CommandCategory, CommandId, CommandSpec, RiskLevel};

use crate::{CommandRoute, Core};

struct Def {
    id: &'static str,
    title: &'static str,
    category: CommandCategory,
    description: &'static str,
    method: &'static str,
    params: serde_json::Value,
    undo_label: &'static str,
    risk: RiskLevel,
}

fn defs() -> Vec<Def> {
    vec![
        Def {
            id: "format.heading1",
            title: "Heading 1",
            category: CommandCategory::Format,
            description: "Apply Heading 1 style to selection",
            method: "document.applyStyle",
            params: json!({"target":{"kind":"selection"},"style":"Heading 1"}),
            undo_label: "WShort: Heading 1",
            risk: RiskLevel::Low,
        },
        Def {
            id: "format.heading2",
            title: "Heading 2",
            category: CommandCategory::Format,
            description: "Apply Heading 2 style to selection",
            method: "document.applyStyle",
            params: json!({"target":{"kind":"selection"},"style":"Heading 2"}),
            undo_label: "WShort: Heading 2",
            risk: RiskLevel::Low,
        },
        Def {
            id: "format.heading3",
            title: "Heading 3",
            category: CommandCategory::Format,
            description: "Apply Heading 3 style to selection",
            method: "document.applyStyle",
            params: json!({"target":{"kind":"selection"},"style":"Heading 3"}),
            undo_label: "WShort: Heading 3",
            risk: RiskLevel::Low,
        },
        Def {
            id: "format.normal",
            title: "Normal",
            category: CommandCategory::Format,
            description: "Apply Normal style to selection",
            method: "document.applyStyle",
            params: json!({"target":{"kind":"selection"},"style":"Normal"}),
            undo_label: "WShort: Normal",
            risk: RiskLevel::Low,
        },
        Def {
            id: "format.bold",
            title: "Bold",
            category: CommandCategory::Format,
            description: "Toggle bold on selection",
            method: "document.setFont",
            params: json!({"target":{"kind":"selection"},"font":{"bold":true}}),
            undo_label: "WShort: Bold",
            risk: RiskLevel::Low,
        },
        Def {
            id: "format.italic",
            title: "Italic",
            category: CommandCategory::Format,
            description: "Toggle italic on selection",
            method: "document.setFont",
            params: json!({"target":{"kind":"selection"},"font":{"italic":true}}),
            undo_label: "WShort: Italic",
            risk: RiskLevel::Low,
        },
        Def {
            id: "insert.bulletList",
            title: "Bullet List",
            category: CommandCategory::Insert,
            description: "Insert bullet list at selection",
            method: "document.insertList",
            params: json!({"kind":"bullet","at":{"kind":"selection"}}),
            undo_label: "WShort: Bullet List",
            risk: RiskLevel::Low,
        },
        Def {
            id: "insert.numberedList",
            title: "Numbered List",
            category: CommandCategory::Insert,
            description: "Insert numbered list at selection",
            method: "document.insertList",
            params: json!({"kind":"numbered","at":{"kind":"selection"}}),
            undo_label: "WShort: Numbered List",
            risk: RiskLevel::Low,
        },
        Def {
            id: "insert.sectionNextPage",
            title: "Section Break (Next Page)",
            category: CommandCategory::Layout,
            description: "Insert next-page section break at selection",
            method: "document.section.insert",
            params: json!({"at":{"kind":"selection"},"kind":"nextPage"}),
            undo_label: "WShort: Section Break",
            risk: RiskLevel::Medium,
        },
        Def {
            id: "reference.updateFields",
            title: "Update Fields",
            category: CommandCategory::Reference,
            description: "Update all document fields",
            method: "document.updateFields",
            params: json!({"scope":"all"}),
            undo_label: "WShort: Update Fields",
            risk: RiskLevel::Medium,
        },
    ]
}

pub fn register_builtins(core: &mut Core) -> wshort_domain::Result<()> {
    for def in defs() {
        let descriptor = crate::methods::descriptor(def.method).ok_or_else(|| {
            wshort_domain::WShortError::MethodNotFound {
                method: def.method.to_owned(),
            }
        })?;
        let spec = CommandSpec {
            id: CommandId::parse(def.id)?,
            title: def.title.to_owned(),
            category: def.category,
            description: def.description.to_owned(),
            permission: descriptor.permission,
            capability: Some(descriptor.capability),
            args_schema: None,
            undo_label: def.undo_label.to_owned(),
            risk: def.risk,
            idempotent: true,
        };
        let route = CommandRoute::new(def.method, def.params)?;
        core.register_command(spec, route)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::Core;
    use crate::{Clock, PortFuture, WordPort};
    use std::sync::Arc;
    use wshort_domain::{
        CapabilitySet, DocumentContext, DocumentInfo, DocumentOp, OpOutcome, SelectionInfo,
        SelectionKind,
    };

    #[derive(Debug)]
    struct W;
    impl WordPort for W {
        fn capabilities(&self) -> CapabilitySet {
            CapabilitySet::all()
        }
        fn context(&self) -> PortFuture<'_, DocumentContext> {
            Box::pin(async {
                Ok(DocumentContext {
                    generation: 1,
                    document: DocumentInfo {
                        name: "d".into(),
                        path: None,
                        read_only: false,
                    },
                    selection: SelectionInfo {
                        kind: SelectionKind::None,
                        text_preview: String::new(),
                        paragraph_index: None,
                    },
                    cursor: None,
                })
            })
        }
        fn apply(&self, _op: DocumentOp) -> PortFuture<'_, OpOutcome> {
            Box::pin(async { Ok(OpOutcome::empty()) })
        }
    }
    #[derive(Debug)]
    struct C;
    impl Clock for C {
        fn now_ms(&self) -> u64 {
            0
        }
    }

    #[test]
    fn registers_curated_builtins() {
        let mut core = Core::new(Arc::new(W), Arc::new(C));
        register_builtins(&mut core).unwrap();
        let all = core.commands();
        assert!(all.len() >= 10);
        let formats = core.commands_by_category(Some(CommandCategory::Format));
        assert!(formats
            .iter()
            .all(|c| c.category == CommandCategory::Format));
        assert!(formats.iter().any(|c| c.id.as_str() == "format.heading1"));
    }
}
