use crate::project_model::{Model, Source, source_path};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::Read,
    path::{Component, Path},
    time::SystemTime,
};

const MAX_GRAPH_BYTES: u64 = 32 * 1024 * 1024;
const MAX_FINDINGS_PER_CONCEPT: usize = 24;

#[derive(Clone, PartialEq, Serialize)]
pub struct Finding {
    pub related: String,
    pub related_concept: Option<String>,
    pub relation: String,
    pub confidence: String,
    pub incoming: bool,
    pub direction_known: bool,
    pub source: Source,
    #[serde(skip)]
    graph_time: SystemTime,
    #[serde(skip)]
    endpoints: [Option<String>; 2],
}

impl Finding {
    pub fn is_current(&self, root: &Path) -> bool {
        let folder = root.join("graphify-out");
        let graph = folder.join("graph.json");
        !crate::project_store::linked(&folder)
            && !crate::project_store::linked(&graph)
            && graph.metadata().and_then(|m| m.modified()).ok() == Some(self.graph_time)
            && current_file(root, &self.source.path, self.graph_time).is_some()
            && self
                .endpoints
                .iter()
                .flatten()
                .filter(|path| path.as_str() != self.source.path.as_str())
                .all(|path| current_file(root, path, self.graph_time).is_some())
    }
}

#[derive(Deserialize)]
struct Graph {
    #[serde(default = "default_directed")]
    directed: bool,
    nodes: Vec<Node>,
    #[serde(alias = "edges")]
    links: Vec<Link>,
}

fn default_directed() -> bool {
    true
}

#[derive(Deserialize)]
struct Node {
    id: String,
    label: String,
    source_file: Option<String>,
    source_location: Option<String>,
}

#[derive(Deserialize)]
struct Link {
    source: String,
    target: String,
    _src: Option<String>,
    _tgt: Option<String>,
    relation: String,
    confidence: Option<String>,
    source_file: Option<String>,
    source_location: Option<String>,
}

fn relative_path(root: &Path, raw: &str) -> Option<String> {
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    let relative = if path.is_absolute() {
        path.strip_prefix(root).ok()?
    } else {
        path
    };
    if relative.as_os_str().is_empty() {
        return None;
    }
    let parts = relative
        .components()
        .filter_map(|part| match part {
            Component::CurDir => None,
            Component::Normal(name) => Some(name.to_str().filter(|name| {
                !name.contains([':', '\0']) && name.trim_end_matches([' ', '.']) == *name
            })),
            _ => Some(None),
        })
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn line_range(location: Option<&str>) -> Option<(usize, usize)> {
    let location = location?.strip_prefix('L')?;
    if let Some((start, end)) = location.split_once('-') {
        let start = start.parse::<usize>().ok()?;
        let end = end.strip_prefix('L').unwrap_or(end).parse::<usize>().ok()?;
        (start > 0 && end >= start).then_some((start, end))
    } else {
        let line = location.parse::<usize>().ok()?;
        (line > 0).then_some((line, line))
    }
}

fn file_source(path: String, range: Option<(usize, usize)>) -> Source {
    Source {
        path,
        kind: "file".into(),
        symbol: None,
        start: range.map(|value| value.0),
        end: range.map(|value| value.1),
    }
}

fn current_file(root: &Path, path: &str, graph_time: SystemTime) -> Option<std::fs::Metadata> {
    let source = file_source(path.into(), None);
    let path = source_path(root, &source).ok()?;
    let metadata = path.metadata().ok()?;
    (metadata.is_file() && metadata.modified().ok()? <= graph_time).then_some(metadata)
}

fn symbol_matches(symbol: &str, label: &str, in_range: bool) -> bool {
    let label = label
        .strip_suffix("()")
        .unwrap_or(label)
        .trim_start_matches('.');
    let symbol = symbol.replace("::", ".");
    let label = label.replace("::", ".");
    symbol == label
        || ((!symbol.contains('.') || in_range)
            && symbol.rsplit('.').next() == label.rsplit('.').next())
}

pub fn load(root: &Path, model: &Model) -> BTreeMap<String, Vec<Finding>> {
    read(root, model).unwrap_or_default()
}

fn read(root: &Path, model: &Model) -> Option<BTreeMap<String, Vec<Finding>>> {
    let folder = root.join("graphify-out");
    let graph_path = folder.join("graph.json");
    if crate::project_store::linked(&folder) || crate::project_store::linked(&graph_path) {
        return None;
    }
    let file = File::open(&graph_path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_GRAPH_BYTES {
        return None;
    }
    let graph_time = metadata.modified().ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_GRAPH_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_GRAPH_BYTES {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let graph: Graph = serde_json::from_slice(bytes).ok()?;

    let mut concepts_by_path = HashMap::<String, Vec<(&str, &Source)>>::new();
    for concept in &model.concepts {
        for source in concept.sources.iter().filter(|s| s.kind == "file") {
            if let Some(path) = relative_path(root, &source.path) {
                concepts_by_path
                    .entry(path)
                    .or_default()
                    .push((&concept.id, source));
            }
        }
    }

    let mut nodes = HashMap::new();
    let mut files = HashMap::new();
    for node in &graph.nodes {
        if node.label.is_empty()
            || node.label.len() > 250
            || node.label.chars().any(char::is_control)
        {
            continue;
        }
        let mut concepts = Vec::new();
        let mut node_path = None;
        if let Some(raw) = node.source_file.as_deref().filter(|path| !path.is_empty()) {
            let Some(path) = relative_path(root, raw) else {
                continue;
            };
            let range = line_range(node.source_location.as_deref());
            for &(id, source) in concepts_by_path.get(&path).into_iter().flatten() {
                let in_range = range
                    .zip(source.start.zip(source.end))
                    .is_some_and(|((start, end), (min, max))| start <= max && end >= min);
                let matches = match source.symbol.as_deref() {
                    Some(symbol) => {
                        (range.is_none() || source.start.is_none() || in_range)
                            && symbol_matches(symbol, &node.label, in_range)
                    }
                    None => source.start.is_none() || in_range,
                };
                if matches && !concepts.contains(&id) {
                    concepts.push(id);
                }
            }
            node_path = Some(path);
        }
        if nodes
            .insert(node.id.as_str(), (node.label.as_str(), node_path, concepts))
            .is_some()
        {
            return None;
        }
    }

    let mut findings = BTreeMap::<String, Vec<Finding>>::new();
    let mut line_counts = HashMap::new();
    for link in &graph.links {
        if !matches!(link.relation.as_str(), "calls" | "imports" | "imports_from") {
            continue;
        }
        let confidence = match link.confidence.as_deref() {
            Some(tag @ ("EXTRACTED" | "INFERRED" | "AMBIGUOUS")) => tag,
            _ => continue,
        };
        let Some(path) = link
            .source_file
            .as_deref()
            .and_then(|file| relative_path(root, file))
        else {
            continue;
        };
        // Undirected NetworkX outputs may swap endpoints during serialization.
        let (from, to, direction_known) = match (&link._src, &link._tgt) {
            (Some(from), Some(to))
                if (from == &link.source && to == &link.target)
                    || (from == &link.target && to == &link.source) =>
            {
                (from, to, true)
            }
            _ if graph.directed => (&link.source, &link.target, true),
            _ => {
                let at_source =
                    |id: &str| nodes.get(id).and_then(|(_, file, _)| file.as_ref()) == Some(&path);
                match (at_source(&link.source), at_source(&link.target)) {
                    (true, false) => (&link.source, &link.target, true),
                    (false, true) => (&link.target, &link.source, true),
                    _ => (&link.source, &link.target, false),
                }
            }
        };
        let (Some((from_label, from_path, from_concepts)), Some((to_label, to_path, to_concepts))) =
            (nodes.get(from.as_str()), nodes.get(to.as_str()))
        else {
            continue;
        };
        if from_concepts.is_empty() && to_concepts.is_empty() {
            continue;
        }
        if [from_path, to_path].into_iter().flatten().any(|path| {
            files
                .entry(path.clone())
                .or_insert_with(|| current_file(root, path, graph_time))
                .is_none()
        }) {
            continue;
        }
        let Some(metadata) = files
            .entry(path.clone())
            .or_insert_with(|| current_file(root, &path, graph_time))
        else {
            continue;
        };
        let range = match link
            .source_location
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            Some(location) => {
                let Some((start, end)) = line_range(Some(location)) else {
                    continue;
                };
                let count = line_counts.entry(path.clone()).or_insert_with(|| {
                    (metadata.len() <= 8 * 1024 * 1024)
                        .then(|| std::fs::read_to_string(root.join(&path)).ok())
                        .flatten()
                        .map_or(0, |text| text.lines().count())
                });
                if end > *count {
                    continue;
                }
                Some((start, end))
            }
            None => None,
        };
        let source = file_source(path, range);
        for (targets, related, other_concepts, incoming) in [
            (from_concepts, *to_label, to_concepts, false),
            (to_concepts, *from_label, from_concepts, true),
        ] {
            for &id in targets {
                let items = findings.entry(id.into()).or_default();
                if items.len() < MAX_FINDINGS_PER_CONCEPT {
                    let mut other = other_concepts.iter().copied().filter(|other| *other != id);
                    let related_concept = other.next().filter(|_| other.next().is_none());
                    let finding = Finding {
                        related: related.into(),
                        related_concept: related_concept
                            .filter(|_| direction_known)
                            .map(str::to_owned),
                        relation: link.relation.clone(),
                        confidence: confidence.into(),
                        incoming: direction_known && incoming,
                        direction_known,
                        source: source.clone(),
                        graph_time,
                        endpoints: [from_path.clone(), to_path.clone()],
                    };
                    if !items.contains(&finding) {
                        items.push(finding);
                    }
                }
            }
        }
    }
    Some(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_model::Concept;
    use serde_json::{Value, json};
    use std::{fs, io, time::Duration};

    fn fixture() -> io::Result<(tempfile::TempDir, Model, Value)> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("graphify-out"))?;
        fs::write(root.path().join("chat.rs"), "fn send() {\n    save();\n}\n")?;
        fs::write(root.path().join("store.rs"), "fn save() {}\n")?;
        let concept = |id: &str, path: &str, symbol: &str, end| {
            let mut source = file_source(path.into(), Some((1, end)));
            source.symbol = Some(symbol.into());
            Concept {
                id: id.into(),
                name: id.into(),
                description: String::new(),
                parent: None,
                sources: vec![source],
            }
        };
        let model = Model {
            version: 1,
            concepts: vec![
                concept("chat", "chat.rs", "send", 3),
                concept("storage", "store.rs", "save", 1),
                concept("unrelated", "chat.rs", "read", 1),
            ],
            ..Model::default()
        };
        // Graphify's undirected exporter preserves the meaningful direction in
        // _src and _tgt even when NetworkX puts the edge in reverse order.
        let graph = json!({
            "directed": false,
            "multigraph": false,
            "nodes": [
                {"id":"send","label":"send()","source_file":".\\chat.rs","source_location":"L1"},
                {"id":"save","label":".save()","source_file":"store.rs","source_location":"L1"}
            ],
            "links": [
                {"source":"save","target":"send","_src":"send","_tgt":"save",
                 "source_file":"chat.rs","source_location":"L2","relation":"calls",
                 "confidence":"INFERRED"}
            ]
        });
        Ok((root, model, graph))
    }

    #[test]
    fn graphify_calls_map_to_concepts_with_source_and_confidence() {
        let (root, model, graph) = fixture().unwrap();
        let path = root.path().join("graphify-out/graph.json");
        fs::write(&path, graph.to_string()).unwrap();
        let evidence = load(root.path(), &model);
        let caller = &evidence["chat"][0];
        let callee = &evidence["storage"][0];
        assert!(!caller.incoming);
        assert!(callee.incoming);
        assert_eq!(caller.related_concept.as_deref(), Some("storage"));
        assert_eq!(callee.related_concept.as_deref(), Some("chat"));
        assert_eq!(caller.confidence, "INFERRED");
        assert_eq!(caller.source.path, "chat.rs");
        assert_eq!(caller.source.start, Some(2));
        assert_eq!(caller.source.end, Some(2));
        assert!(caller.is_current(root.path()));
        assert!(!evidence.contains_key("unrelated"));
    }

    #[test]
    fn graphify_is_optional_and_rejects_stale_and_outside_findings() {
        let (root, model, mut graph) = fixture().unwrap();
        let path = root.path().join("graphify-out/graph.json");
        assert!(load(root.path(), &model).is_empty());
        fs::write(&path, "{draft").unwrap();
        assert!(load(root.path(), &model).is_empty());
        graph["links"][0]["source_file"] = "../outside.rs".into();
        fs::write(&path, graph.to_string()).unwrap();
        assert!(load(root.path(), &model).is_empty());

        graph["links"][0]["source_file"] = "chat.rs".into();
        fs::write(&path, graph.to_string()).unwrap();
        let evidence = load(root.path(), &model);
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        File::options()
            .write(true)
            .open(root.path().join("store.rs"))
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(before + Duration::from_secs(2)))
            .unwrap();
        assert!(!evidence["chat"][0].is_current(root.path()));
        assert!(load(root.path(), &model).is_empty());
    }
}
