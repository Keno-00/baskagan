//! Approved changes to the Systems model, replayed over the latest source scan.
use crate::project_model::{Concept, Connection, Model, Source, source_path};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::Path,
    sync::Mutex,
};

const FILE: &str = "graph-corrections.json";
const MAX_STORAGE: usize = 8 * 1024 * 1024;
const MAX_SOURCE: usize = 4 * 1024 * 1024;
const MAX_CORRECTIONS: usize = 512;
const KINDS: [&str; 5] = ["calls", "data", "triggers", "depends", "relates"];
static UPDATES: Mutex<()> = Mutex::new(());

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Rename {
        concept: String,
        name: String,
    },
    Describe {
        concept: String,
        description: String,
    },
    Relate {
        from: String,
        to: String,
        kind: String,
        #[serde(default, rename = "previousKind")]
        previous_kind: Option<String>,
        description: String,
    },
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub change: Change,
    pub before: Option<String>,
    pub after: String,
    pub sources: Vec<Source>,
    revision: u64,
    concepts: Vec<Concept>,
    evidence: Vec<Evidence>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Evidence {
    source: Source,
    fingerprint: Option<String>,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Issue {
    pub concepts: Vec<String>,
    pub message: String,
}

#[derive(Serialize, Deserialize)]
struct Ledger {
    version: u32,
    revision: u64,
    entries: Vec<Proposal>,
}

impl Default for Ledger {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            entries: Vec::new(),
        }
    }
}

impl Change {
    fn targets(&self) -> Vec<&str> {
        match self {
            Self::Rename { concept, .. } | Self::Describe { concept, .. } => vec![concept],
            Self::Relate { from, to, .. } => vec![from, to],
        }
    }

    fn valid(&self) -> bool {
        let text =
            |s: &str, max: usize| !s.trim().is_empty() && s.len() <= max && !s.contains('\0');
        let valid_id = |id: &str| {
            !id.is_empty()
                && id.len() <= 100
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        };
        self.targets().iter().all(|id| valid_id(id))
            && match self {
                Self::Rename { name, .. } => text(name, 120),
                Self::Describe { description, .. } => text(description, 8000),
                Self::Relate {
                    from,
                    to,
                    kind,
                    previous_kind,
                    description,
                } => {
                    from != to
                        && KINDS.contains(&kind.as_str())
                        && previous_kind.as_deref().is_none_or(|k| KINDS.contains(&k))
                        && text(description, 2000)
                }
            }
    }

    fn before(&self, model: &Model) -> Option<String> {
        match self {
            Self::Rename { concept, .. } => model
                .concepts
                .iter()
                .find(|c| c.id == *concept)
                .map(|c| c.name.clone()),
            Self::Describe { concept, .. } => model
                .concepts
                .iter()
                .find(|c| c.id == *concept)
                .map(|c| c.description.clone()),
            Self::Relate {
                from,
                to,
                kind,
                previous_kind,
                ..
            } => model
                .connections
                .iter()
                .find(|e| {
                    e.from == *from
                        && e.to == *to
                        && e.kind == *previous_kind.as_ref().unwrap_or(kind)
                })
                .map(|e| format!("{} · {}", e.kind, e.description)),
        }
    }

    fn after(&self) -> String {
        match self {
            Self::Rename { name, .. } => name.clone(),
            Self::Describe { description, .. } => description.clone(),
            Self::Relate {
                kind, description, ..
            } => format!("{kind} · {description}"),
        }
    }

    fn supersedes(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Rename { concept, .. }, Self::Rename { concept: older, .. })
            | (Self::Describe { concept, .. }, Self::Describe { concept: older, .. }) => {
                concept == older
            }
            (
                Self::Relate {
                    from,
                    to,
                    kind,
                    previous_kind,
                    ..
                },
                Self::Relate {
                    from: older_from,
                    to: older_to,
                    kind: older_kind,
                    ..
                },
            ) => {
                from == older_from
                    && to == older_to
                    && (kind == older_kind || previous_kind.as_ref() == Some(older_kind))
            }
            _ => false,
        }
    }

    fn render(&self, model: &mut Model, needs_review: bool) {
        match self {
            Self::Rename { concept, name } => {
                if let Some(node) = model.concepts.iter_mut().find(|c| c.id == *concept) {
                    node.name.clone_from(name);
                }
            }
            Self::Describe {
                concept,
                description,
            } => {
                if let Some(node) = model.concepts.iter_mut().find(|c| c.id == *concept) {
                    node.description.clone_from(description);
                }
            }
            Self::Relate {
                from,
                to,
                kind,
                previous_kind,
                description,
            } => {
                model.connections.retain(|e| {
                    e.from != *from
                        || e.to != *to
                        || (e.kind != *kind && previous_kind.as_ref() != Some(&e.kind))
                });
                model.connections.push(Connection {
                    from: from.clone(),
                    to: to.clone(),
                    kind: kind.clone(),
                    description: description.clone(),
                    uncertain: needs_review,
                });
            }
        }
    }
}

fn load(root: &Path) -> Result<Ledger, String> {
    let folder = root.join(".dado");
    let path = folder.join(FILE);
    if crate::project_store::linked(&folder) || crate::project_store::linked(&path) {
        return Err("Graph corrections cannot follow links.".into());
    }
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Ledger::default()),
        Err(error) => return Err(format!("Could not open graph corrections: {error}")),
    };
    let mut bytes = Vec::new();
    file.take(MAX_STORAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_STORAGE {
        return Err("Graph corrections are too large.".into());
    }
    let ledger: Ledger = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not read graph corrections: {error}"))?;
    if ledger.version != 1
        || ledger.entries.len() > MAX_CORRECTIONS
        || ledger
            .entries
            .windows(2)
            .any(|entries| entries[0].revision >= entries[1].revision)
        || ledger.entries.iter().any(|entry| {
            !entry.change.valid()
                || entry.revision >= ledger.revision
                || entry.after != entry.change.after()
                || entry
                    .concepts
                    .iter()
                    .map(|c| c.id.as_str())
                    .collect::<Vec<_>>()
                    != entry.change.targets()
        })
    {
        return Err("Graph corrections have an unsupported format.".into());
    }
    Ok(ledger)
}

fn save(root: &Path, ledger: &Ledger) -> Result<(), String> {
    use std::io::Write;
    let data = serde_json::to_vec_pretty(ledger).map_err(|error| error.to_string())?;
    if data.len() > MAX_STORAGE || ledger.entries.len() > MAX_CORRECTIONS {
        return Err("Graph corrections are too large.".into());
    }
    let folder = crate::project_store::storage(root)?;
    let path = folder.join(FILE);
    if crate::project_store::linked(&path) {
        return Err("Graph corrections cannot follow links.".into());
    }
    let mut temporary = tempfile::NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
    temporary.write_all(&data).map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn fingerprint(root: &Path, source: &Source) -> Option<String> {
    let path = source_path(root, source).ok()?;
    if !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_SOURCE as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_SOURCE {
        return None;
    }
    match (source.start, source.end) {
        (None, None) => Some(crate::agent::snapshot::revision(&bytes)),
        (Some(start), Some(end)) if start > 0 && end >= start => {
            let text = std::str::from_utf8(&bytes).ok()?;
            let range = text
                .lines()
                .skip(start - 1)
                .take(end - start + 1)
                .collect::<Vec<_>>();
            let contains_symbol = source.symbol.as_deref().is_none_or(|symbol| {
                let name = symbol.rsplit([':', '.']).next().unwrap_or(symbol);
                range.iter().any(|line| {
                    line.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|token| token == name)
                })
            });
            (range.len() == end - start + 1 && contains_symbol)
                .then(|| crate::agent::snapshot::revision(range.join("\n").as_bytes()))
        }
        _ => None,
    }
}

fn preview_in(
    root: &Path,
    model: &Model,
    ledger: &Ledger,
    change: Change,
) -> Result<Proposal, String> {
    if !change.valid() {
        return Err("Invalid graph change.".into());
    }
    let (visible, _) = reconcile(root, model, ledger);
    let concepts = change
        .targets()
        .into_iter()
        .map(|target| {
            visible
                .concepts
                .iter()
                .find(|c| c.id == target)
                .cloned()
                .ok_or_else(|| format!("Concept {target} is unavailable."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let before = change.before(&visible);
    if let Change::Relate {
        from,
        to,
        kind,
        previous_kind,
        ..
    } = &change
    {
        if previous_kind.is_some() && before.is_none() {
            return Err("The selected relationship is unavailable.".into());
        }
        let count = |k: &str| {
            visible
                .connections
                .iter()
                .filter(|e| e.from == *from && e.to == *to && e.kind == k)
                .count()
        };
        let previous = previous_kind.as_deref().unwrap_or(kind);
        if count(previous) > 1 || kind != previous && count(kind) != 0 {
            return Err("More than one relationship matches this change.".into());
        }
        if before.is_none() && visible.connections.len() >= 8000 {
            return Err("The Systems model already contains 8000 connections.".into());
        }
    }
    let after = change.after();
    if before.as_deref() == Some(after.as_str()) {
        return Err("That graph change is already present.".into());
    }
    let mut sources = Vec::new();
    for source in concepts.iter().flat_map(|c| &c.sources) {
        if !sources.contains(source) {
            sources.push(source.clone());
        }
    }
    let evidence = sources
        .iter()
        .filter(|source| source.kind == "file")
        .map(|source| Evidence {
            source: source.clone(),
            fingerprint: fingerprint(root, source),
        })
        .collect();
    Ok(Proposal {
        change,
        before,
        after,
        sources,
        revision: ledger.revision,
        concepts,
        evidence,
    })
}

pub fn preview(root: &Path, model: &Model, change: Change) -> Result<Proposal, String> {
    preview_in(root, model, &load(root)?, change)
}

pub fn apply(root: &Path, model: &Model, proposal: &Proposal) -> Result<(), String> {
    let _guard = UPDATES
        .lock()
        .map_err(|_| "Graph correction lock unavailable.")?;
    let mut ledger = load(root)?;
    if ledger.entries.last() == Some(proposal) {
        return Ok(());
    }
    let current = preview_in(root, model, &ledger, proposal.change.clone())?;
    if current != *proposal {
        return Err("The graph or its source changed. Review a new proposal.".into());
    }
    ledger.entries.push(current);
    ledger.revision = ledger
        .revision
        .checked_add(1)
        .ok_or("Graph correction revision overflow.")?;
    save(root, &ledger)
}

pub fn undo_matching(root: &Path, proposal: &Proposal) -> Result<(), String> {
    let _guard = UPDATES
        .lock()
        .map_err(|_| "Graph correction lock unavailable.")?;
    let mut ledger = load(root)?;
    if ledger.entries.last() != Some(proposal) {
        return Err("Undo newer graph changes first.".into());
    }
    ledger.entries.pop();
    ledger.revision = ledger
        .revision
        .checked_add(1)
        .ok_or("Graph correction revision overflow.")?;
    save(root, &ledger)
}

pub fn overlay(root: &Path, model: &Model) -> Result<(Model, Vec<Issue>), String> {
    Ok(reconcile(root, model, &load(root)?))
}

pub(crate) fn stabilize_ids(root: &Path, model: &mut Model) -> Result<(), String> {
    restore_moved_ids(root, model, &load(root)?);
    Ok(())
}

fn same_evidence(root: &Path, evidence: &Evidence, sources: &[&Source]) -> bool {
    let Some(expected) = &evidence.fingerprint else {
        return false;
    };
    let same = |s: &&Source| fingerprint(root, s).as_ref() == Some(expected);
    if sources
        .iter()
        .any(|s| s.path == evidence.source.path && s.symbol == evidence.source.symbol && same(s))
    {
        return true;
    }
    let Some(symbol) = &evidence.source.symbol else {
        return false;
    };
    sources
        .iter()
        .filter(|s| s.symbol.as_ref() == Some(symbol) && same(s))
        .take(2)
        .count()
        == 1
}

fn restore_moved_ids(root: &Path, model: &mut Model, ledger: &Ledger) {
    if ledger.entries.is_empty() {
        return;
    }
    let mut known = HashSet::new();
    let protected: HashSet<_> = ledger
        .entries
        .iter()
        .flat_map(|entry| entry.change.targets())
        .collect();
    let mut proposed = Vec::new();
    for entry in ledger.entries.iter().rev() {
        for saved in &entry.concepts {
            if !known.insert(&saved.id)
                || model.concepts.iter().any(|current| current.id == saved.id)
            {
                continue;
            }
            let anchors = entry
                .evidence
                .iter()
                .filter(|item| {
                    item.source.symbol.is_some()
                        && item.fingerprint.is_some()
                        && saved.sources.contains(&item.source)
                })
                .collect::<Vec<_>>();
            if anchors.is_empty() {
                continue;
            }
            let mut matches = model.concepts.iter().filter(|current| {
                if current.parent.is_none() != saved.parent.is_none()
                    || protected.contains(current.id.as_str())
                {
                    return false;
                }
                let sources = current.sources.iter().collect::<Vec<_>>();
                anchors
                    .iter()
                    .all(|item| same_evidence(root, item, &sources))
            });
            if let Some(found) = matches.next() {
                if matches.next().is_none() {
                    proposed.push((found.id.clone(), saved.id.clone()));
                }
            }
        }
    }
    let mut counts = HashMap::new();
    for (current, _) in &proposed {
        *counts.entry(current.clone()).or_insert(0) += 1;
    }
    let remap: HashMap<_, _> = proposed
        .into_iter()
        .filter(|(current, _)| counts[current] == 1)
        .collect();
    let update = |id: &mut String| {
        if let Some(stable) = remap.get(id) {
            id.clone_from(stable);
        }
    };
    for concept in &mut model.concepts {
        update(&mut concept.id);
        if let Some(parent) = &mut concept.parent {
            update(parent);
        }
    }
    for connection in &mut model.connections {
        update(&mut connection.from);
        update(&mut connection.to);
    }
}

fn reconcile(root: &Path, model: &Model, ledger: &Ledger) -> (Model, Vec<Issue>) {
    if ledger.entries.is_empty() {
        return (model.clone(), Vec::new());
    }
    let mut model = model.clone();
    restore_moved_ids(root, &mut model, ledger);
    let mut visible = model.clone();
    let mut issues = Vec::new();
    let Some(root_id) = model
        .concepts
        .iter()
        .find(|c| c.parent.is_none())
        .map(|c| c.id.clone())
    else {
        return (visible, issues);
    };
    for (index, entry) in ledger.entries.iter().enumerate() {
        let targets = entry.change.targets();
        let current_sources = model
            .concepts
            .iter()
            .filter(|c| targets.contains(&c.id.as_str()))
            .flat_map(|c| &c.sources)
            .collect::<Vec<_>>();
        let mut missing = false;
        for saved in &entry.concepts {
            if model.concepts.iter().any(|c| c.id == saved.id) {
                continue;
            }
            missing = true;
            if visible.concepts.iter().any(|c| c.id == saved.id) {
                continue;
            }
            let mut retained = saved.clone();
            if !retained
                .parent
                .as_ref()
                .is_some_and(|parent| visible.concepts.iter().any(|c| c.id == *parent))
            {
                retained.parent = Some(root_id.clone());
            }
            retained.sources.clear();
            visible.concepts.push(retained);
        }
        let before = entry.change.before(&visible);
        let agrees = before.as_deref() == Some(entry.after.as_str());
        let changed_claim = before != entry.before && !agrees;
        let changed_evidence = entry
            .evidence
            .iter()
            .any(|e| !same_evidence(root, e, &current_sources));
        let message = if missing {
            Some("A concept in this correction is missing from the refreshed model.".to_owned())
        } else if changed_claim {
            Some(format!(
                "The refreshed graph says: {}",
                before.as_deref().unwrap_or("Relationship unavailable.")
            ))
        } else if changed_evidence {
            Some("The supporting source changed or is unavailable.".to_owned())
        } else {
            None
        };
        let needs_review = message.is_some();
        if let Some(message) = message.filter(|_| {
            !ledger.entries[index + 1..]
                .iter()
                .any(|later| later.change.supersedes(&entry.change))
        }) {
            issues.push(Issue {
                concepts: targets.into_iter().map(str::to_owned).collect(),
                message: format!("{message} Saved correction: {}", entry.after),
            });
        }
        entry.change.render(&mut visible, needs_review);
    }
    (visible, issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(path: &str, lines: (usize, usize), id: &str) -> Model {
        Model {
            version: 1,
            concepts: vec![
                Concept {
                    id: "root".into(),
                    name: "Project".into(),
                    description: "Example project".into(),
                    parent: None,
                    sources: vec![],
                },
                Concept {
                    id: id.into(),
                    name: "Storage".into(),
                    description: "Chat owns storage.".into(),
                    parent: Some("root".into()),
                    sources: vec![Source {
                        path: path.into(),
                        kind: "file".into(),
                        symbol: Some("save".into()),
                        start: Some(lines.0),
                        end: Some(lines.1),
                    }],
                },
            ],
            ..Model::default()
        }
    }

    #[test]
    fn approval_survives_reopening_and_moves_then_reports_disputed_source() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::write(root.join("old.rs"), "fn save() { write(); }\n").unwrap();
        let original = model("old.rs", (1, 1), "storage");
        let proposal = preview(
            root,
            &original,
            Change::Describe {
                concept: "storage".into(),
                description: "The storage module owns the saved history.".into(),
            },
        )
        .unwrap();
        assert_eq!(proposal.before.as_deref(), Some("Chat owns storage."));
        apply(root, &original, &proposal).unwrap();
        apply(root, &original, &proposal).unwrap();
        assert_eq!(load(root).unwrap().entries.len(), 1);
        let (visible, issues) = overlay(root, &original).unwrap();
        assert_eq!(visible.concepts[1].description, proposal.after);
        assert!(issues.is_empty());

        std::fs::remove_file(root.join("old.rs")).unwrap();
        std::fs::write(
            root.join("new.rs"),
            "// New header\nfn save() { write(); }\n",
        )
        .unwrap();
        let mut refreshed = model("new.rs", (2, 2), "new-storage");
        let (visible, issues) = overlay(root, &refreshed).unwrap();
        assert_eq!(visible.concepts.len(), 2);
        assert_eq!(visible.concepts[1].id, "storage");
        assert_eq!(visible.concepts[1].sources[0].path, "new.rs");
        assert_eq!(visible.concepts[1].sources[0].start, Some(2));
        assert!(issues.is_empty());

        assert_eq!(refreshed.concepts[1].id, "new-storage");
        stabilize_ids(root, &mut refreshed).unwrap();
        assert_eq!(refreshed.concepts[1].id, "storage");
        std::fs::write(
            root.join("new.rs"),
            "// New header\nfn save() { delegate(); }\n",
        )
        .unwrap();
        refreshed.concepts[1].description = "A service owns storage.".into();
        let (visible, issues) = overlay(root, &refreshed).unwrap();
        assert_eq!(visible.concepts[1].description, proposal.after);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].message.contains("A service owns storage."));
        undo_matching(root, &proposal).unwrap();
        assert_eq!(
            overlay(root, &refreshed).unwrap().0.concepts[1].description,
            "A service owns storage."
        );
    }

    #[test]
    fn a_source_edit_invalidates_a_pending_relationship_and_newer_edits_guard_undo() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::write(root.join("storage.rs"), "fn save() { write(); }\n").unwrap();
        let base = model("storage.rs", (1, 1), "storage");
        let change = Change::Relate {
            from: "root".into(),
            to: "storage".into(),
            kind: "depends".into(),
            previous_kind: None,
            description: "The project relies on storage.".into(),
        };
        let proposal = preview(root, &base, change.clone()).unwrap();
        std::fs::write(root.join("storage.rs"), "fn save() { write_all(); }\n").unwrap();
        assert!(apply(root, &base, &proposal).is_err());
        let proposal = preview(root, &base, change).unwrap();
        apply(root, &base, &proposal).unwrap();
        let renaming = preview(
            root,
            &base,
            Change::Rename {
                concept: "storage".into(),
                name: "Conversation storage".into(),
            },
        )
        .unwrap();
        apply(root, &base, &renaming).unwrap();
        assert!(undo_matching(root, &proposal).is_err());
        undo_matching(root, &renaming).unwrap();
        assert_eq!(overlay(root, &base).unwrap().0.connections.len(), 1);
        undo_matching(root, &proposal).unwrap();
        assert!(overlay(root, &base).unwrap().0.connections.is_empty());
    }
}
