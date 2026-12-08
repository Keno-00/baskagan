use crate::{graph_corrections, project_model};
use serde_json::{Value, json};
use std::path::Path;

pub fn is_tool(name: &str) -> bool {
    matches!(name, "sde_systems_view" | "sde_propose_graph_edit")
}

pub fn schemas() -> Vec<Value> {
    vec![
        json!({"type":"function","name":"sde_systems_view","description":"Find a concept by ID or name and change the current Systems view at the user's request. Choose focus, details, show_related, hide_related, open_source, or back. Ambiguous names return choices. open_source accepts a 1-based source index, or uses the only source.","inputSchema":{"type":"object","properties":{"action":{"enum":["focus","details","show_related","hide_related","open_source","back"]},"concept":{"type":"string"},"sourceIndex":{"type":"integer","minimum":1}},"required":["action"],"additionalProperties":false}}),
        json!({"type":"function","name":"sde_propose_graph_edit","description":"Present one graph edit for explicit user approval in chat. Use a concept ID. For relate, previousKind identifies the existing relationship to correct; omit it to add a relationship. This tool never applies the edit.","inputSchema":{"type":"object","properties":{"op":{"enum":["rename","describe","relate"]},"concept":{"type":"string"},"name":{"type":"string"},"description":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"},"kind":{"enum":["calls","data","triggers","depends","relates"]},"previousKind":{"type":["string","null"]}},"required":["op"],"additionalProperties":false}}),
    ]
}

pub fn view(root: &Path, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().ok_or("Missing view action.")?;
    if action == "back" {
        return Ok(json!({"action":action}));
    }
    if !matches!(
        action,
        "focus" | "details" | "show_related" | "hide_related" | "open_source"
    ) {
        return Err("Unknown Systems view action.".into());
    }
    let base = project_model::read_model(root)?;
    let (model, _) = graph_corrections::overlay(root, &base)?;
    let query = args["concept"]
        .as_str()
        .ok_or("Choose a concept by ID or name.")?
        .trim();
    if query.is_empty() {
        return Err("Choose a concept by ID or name.".into());
    }
    let exact = model.concepts.iter().find(|c| c.id == query);
    let candidates: Vec<_> = if let Some(concept) = exact {
        vec![concept]
    } else {
        let query = query.to_lowercase();
        let exact_names: Vec<_> = model
            .concepts
            .iter()
            .filter(|c| c.name.to_lowercase() == query)
            .collect();
        if exact_names.is_empty() {
            model
                .concepts
                .iter()
                .filter(|c| c.name.to_lowercase().contains(&query))
                .take(16)
                .collect()
        } else {
            exact_names
        }
    };
    let [concept] = candidates.as_slice() else {
        return Ok(
            json!({"choices":candidates.iter().take(16).map(|c|json!({"id":c.id,"name":c.name})).collect::<Vec<_>>()}),
        );
    };
    let source = if action == "open_source" {
        let index = args["sourceIndex"]
            .as_u64()
            .or_else(|| (concept.sources.len() == 1).then_some(1));
        if let Some(index) = index {
            let source = index
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| concept.sources.get(i))
                .ok_or("That source index is unavailable.")?;
            project_model::source_path(root, source)?;
            Some(source)
        } else {
            return Ok(json!({"sources":concept.sources,"concept":concept.id}));
        }
    } else {
        None
    };
    Ok(json!({"action":action,"id":concept.id,"name":concept.name,"source":source}))
}
