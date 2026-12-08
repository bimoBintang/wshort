//! Deterministic dependency planning.
//!
//! A missing or incompatible dependency blocks only the plugins that need it,
//! so unrelated plugins still load. Cycles are a hard error because no valid
//! order exists. The planner never touches the filesystem.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use wshort_domain::{Result, WShortError};

use crate::manifest::PluginManifest;

/// Why a plugin cannot enter the load order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    MissingDependency {
        dependency: String,
    },
    IncompatibleDependency {
        dependency: String,
        required: String,
        found: String,
    },
    DependencyBlocked {
        dependency: String,
    },
}

impl fmt::Display for BlockReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDependency { dependency } => {
                write!(f, "missing dependency {dependency}")
            }
            Self::IncompatibleDependency {
                dependency,
                required,
                found,
            } => write!(
                f,
                "dependency {dependency} requires {required}, found {found}"
            ),
            Self::DependencyBlocked { dependency } => {
                write!(f, "dependency {dependency} is blocked")
            }
        }
    }
}

/// Load order plus the set of plugins that cannot be loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadPlan {
    order: Vec<String>,
    blocked: BTreeMap<String, BlockReason>,
}

impl LoadPlan {
    /// Plugin ids in a valid load order (dependencies first, lexical tie-break).
    #[must_use]
    pub fn order(&self) -> &[String] {
        &self.order
    }

    #[must_use]
    pub fn blocked(&self) -> &BTreeMap<String, BlockReason> {
        &self.blocked
    }

    #[must_use]
    pub fn is_blocked(&self, id: &str) -> bool {
        self.blocked.contains_key(id)
    }

    /// Fail closed when a caller tries to load an id that is not loadable.
    pub fn ensure_loadable(&self, id: &str) -> Result<()> {
        if self.order.iter().any(|candidate| candidate == id) {
            return Ok(());
        }
        match self.blocked.get(id) {
            Some(BlockReason::MissingDependency { dependency }) => {
                Err(WShortError::PluginDependencyMissing {
                    plugin: id.to_owned(),
                    dependency: dependency.clone(),
                })
            }
            Some(reason) => Err(WShortError::PluginFailure {
                id: id.to_owned(),
                reason: reason.to_string(),
            }),
            None => Err(WShortError::PluginFailure {
                id: id.to_owned(),
                reason: "plugin is not part of the load plan".to_owned(),
            }),
        }
    }
}

/// Build a load plan from already-parsed manifests.
///
/// Duplicate ids and cycles are errors. Missing or incompatible dependencies
/// mark the affected plugins (and their dependents) as blocked.
pub fn plan(manifests: &[PluginManifest]) -> Result<LoadPlan> {
    let references: Vec<&PluginManifest> = manifests.iter().collect();
    plan_refs(&references)
}

/// Same as [`plan`], but takes borrowed manifests so discovery does not need
/// to clone them.
pub fn plan_refs(manifests: &[&PluginManifest]) -> Result<LoadPlan> {
    let mut by_id: BTreeMap<String, &PluginManifest> = BTreeMap::new();
    for manifest in manifests {
        let manifest = *manifest;
        if by_id.insert(manifest.id.clone(), manifest).is_some() {
            return Err(WShortError::PluginDuplicateId {
                id: manifest.id.clone(),
            });
        }
    }

    let mut blocked = BTreeMap::new();
    for (id, manifest) in &by_id {
        for (dependency, requirement) in &manifest.dependencies {
            match by_id.get(dependency) {
                None => {
                    blocked.insert(
                        id.clone(),
                        BlockReason::MissingDependency {
                            dependency: dependency.clone(),
                        },
                    );
                    break;
                }
                Some(found) if !requirement.matches(&found.version) => {
                    blocked.insert(
                        id.clone(),
                        BlockReason::IncompatibleDependency {
                            dependency: dependency.clone(),
                            required: requirement.to_string(),
                            found: found.version.to_string(),
                        },
                    );
                    break;
                }
                Some(_) => {}
            }
        }
    }

    // A plugin whose dependency is blocked is blocked too. Iterate to a fixed
    // point so chains A -> B -> C are all removed from the order.
    loop {
        let mut newly_blocked = Vec::new();
        for (id, manifest) in &by_id {
            if blocked.contains_key(id) {
                continue;
            }
            if let Some(dependency) = manifest
                .dependencies
                .keys()
                .find(|dependency| blocked.contains_key(*dependency))
            {
                newly_blocked.push((
                    id.clone(),
                    BlockReason::DependencyBlocked {
                        dependency: dependency.clone(),
                    },
                ));
            }
        }
        if newly_blocked.is_empty() {
            break;
        }
        for (id, reason) in newly_blocked {
            blocked.insert(id, reason);
        }
    }

    let active: BTreeSet<String> = by_id
        .keys()
        .filter(|id| !blocked.contains_key(*id))
        .cloned()
        .collect();

    let mut indegree: BTreeMap<String, usize> = active.iter().map(|id| (id.clone(), 0)).collect();
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in &active {
        let manifest = by_id.get(id).ok_or_else(|| WShortError::Internal {
            message: format!("missing manifest for active plugin {id}"),
        })?;
        for dependency in manifest.dependencies.keys() {
            if active.contains(dependency) {
                if let Some(value) = indegree.get_mut(id) {
                    *value += 1;
                }
                dependents
                    .entry(dependency.clone())
                    .or_default()
                    .insert(id.clone());
            }
        }
    }

    let mut ready: BTreeSet<String> = indegree
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut order = Vec::with_capacity(active.len());
    while let Some(id) = ready.pop_first() {
        order.push(id.clone());
        if let Some(children) = dependents.get(&id) {
            for child in children {
                if let Some(count) = indegree.get_mut(child) {
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(child.clone());
                    }
                }
            }
        }
    }

    if order.len() != active.len() {
        let cycle = find_cycle(&active, &by_id, &blocked)?;
        return Err(WShortError::PluginDependencyCycle {
            cycle: cycle.join(" -> "),
        });
    }

    Ok(LoadPlan { order, blocked })
}

fn find_cycle(
    active: &BTreeSet<String>,
    by_id: &BTreeMap<String, &PluginManifest>,
    blocked: &BTreeMap<String, BlockReason>,
) -> Result<Vec<String>> {
    let mut state: BTreeMap<String, u8> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();

    for start in active {
        if state.get(start).copied().unwrap_or(0) != 0 {
            continue;
        }
        if let Some(cycle) = visit(start, active, by_id, blocked, &mut state, &mut stack)? {
            return Ok(cycle);
        }
    }

    Err(WShortError::Internal {
        message: "dependency order is incomplete but no cycle was found".to_owned(),
    })
}

fn visit(
    node: &str,
    active: &BTreeSet<String>,
    by_id: &BTreeMap<String, &PluginManifest>,
    blocked: &BTreeMap<String, BlockReason>,
    state: &mut BTreeMap<String, u8>,
    stack: &mut Vec<String>,
) -> Result<Option<Vec<String>>> {
    state.insert(node.to_owned(), 1);
    stack.push(node.to_owned());

    let manifest = by_id.get(node).ok_or_else(|| WShortError::Internal {
        message: format!("missing manifest for active plugin {node}"),
    })?;
    for dependency in manifest.dependencies.keys() {
        if !active.contains(dependency) || blocked.contains_key(dependency) {
            continue;
        }
        match state.get(dependency).copied().unwrap_or(0) {
            0 => {
                if let Some(cycle) = visit(dependency, active, by_id, blocked, state, stack)? {
                    return Ok(Some(cycle));
                }
            }
            1 => {
                let start = stack
                    .iter()
                    .position(|candidate| candidate == dependency)
                    .unwrap_or(0);
                let mut cycle: Vec<String> = stack[start..].to_vec();
                cycle.push(dependency.clone());
                return Ok(Some(cycle));
            }
            _ => {}
        }
    }

    stack.pop();
    state.insert(node.to_owned(), 2);
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn manifest(id: &str, version: &str, dependencies: &[(&str, &str)]) -> PluginManifest {
        let deps: BTreeMap<String, String> = dependencies
            .iter()
            .map(|(id, requirement)| ((*id).to_owned(), (*requirement).to_owned()))
            .collect();
        let raw = serde_json::json!({
            "schemaVersion": 1,
            "id": id,
            "name": id,
            "version": version,
            "apiVersion": "^1",
            "author": { "name": "WShort" },
            "entry": "main.js",
            "dependencies": deps,
        });
        PluginManifest::from_json(raw.to_string().as_bytes(), id).unwrap()
    }

    #[test]
    fn orders_dependencies_before_dependents() {
        let manifests = vec![
            manifest("@a/app", "1.0.0", &[("@a/lib", "^1")]),
            manifest("@a/lib", "1.2.0", &[]),
            manifest("@a/z", "1.0.0", &[]),
        ];
        let plan = plan(&manifests).unwrap();
        assert_eq!(plan.order(), ["@a/lib", "@a/app", "@a/z"]);
        assert!(plan.blocked().is_empty());
    }

    #[test]
    fn missing_dependency_blocks_the_dependent_only() {
        let manifests = vec![
            manifest("@a/app", "1.0.0", &[("@a/lib", "^1")]),
            manifest("@a/other", "1.0.0", &[]),
        ];
        let plan = plan(&manifests).unwrap();
        assert_eq!(plan.order(), ["@a/other"]);
        assert_eq!(
            plan.blocked().get("@a/app"),
            Some(&BlockReason::MissingDependency {
                dependency: "@a/lib".to_owned()
            })
        );
        assert_eq!(
            plan.ensure_loadable("@a/app").unwrap_err().code(),
            "WSH-PLUG-0403"
        );
    }

    #[test]
    fn incompatible_dependency_is_reported_with_versions() {
        let manifests = vec![
            manifest("@a/app", "1.0.0", &[("@a/lib", "^2")]),
            manifest("@a/lib", "1.2.0", &[]),
        ];
        let plan = plan(&manifests).unwrap();
        assert_eq!(
            plan.blocked().get("@a/app"),
            Some(&BlockReason::IncompatibleDependency {
                dependency: "@a/lib".to_owned(),
                required: "^2".to_owned(),
                found: "1.2.0".to_owned(),
            })
        );
    }

    #[test]
    fn blocked_dependency_propagates_to_dependents() {
        let manifests = vec![
            manifest("@a/top", "1.0.0", &[("@a/mid", "^1")]),
            manifest("@a/mid", "1.0.0", &[("@a/missing", "^1")]),
        ];
        let plan = plan(&manifests).unwrap();
        assert!(plan.order().is_empty());
        assert!(matches!(
            plan.blocked().get("@a/top"),
            Some(BlockReason::DependencyBlocked { .. })
        ));
    }

    #[test]
    fn cycles_are_hard_errors() {
        let manifests = vec![
            manifest("@a/one", "1.0.0", &[("@a/two", "^1")]),
            manifest("@a/two", "1.0.0", &[("@a/one", "^1")]),
        ];
        let error = plan(&manifests).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0402");
        assert!(error.to_string().contains("@a/one"));
        assert!(error.to_string().contains("@a/two"));
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let manifests = vec![
            manifest("@a/dup", "1.0.0", &[]),
            manifest("@a/dup", "2.0.0", &[]),
        ];
        assert_eq!(plan(&manifests).unwrap_err().code(), "WSH-PLUG-0406");
    }

    #[test]
    fn order_is_independent_of_input_order() {
        let forward = vec![
            manifest("@a/lib", "1.0.0", &[]),
            manifest("@a/app", "1.0.0", &[("@a/lib", "^1")]),
        ];
        let mut backward = forward.clone();
        backward.reverse();
        assert_eq!(
            plan(&forward).unwrap().order(),
            plan(&backward).unwrap().order()
        );
    }
}
