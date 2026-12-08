//! Shared project scan policy. Rules are data, never agent permissions.
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Component, Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ignore,
    Summary,
    #[default]
    Include,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub path: String,
    pub level: Level,
    pub reason: String,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: u32,
    pub rules: Vec<Rule>,
}
impl Policy {
    pub fn included_below(&self, root: &Path, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(root) else {
            return false;
        };
        let prefix = format!("{}/", relative.to_string_lossy().replace('\\', "/"));
        self.rules
            .iter()
            .any(|r| r.level == Level::Include && r.path.starts_with(&prefix))
    }
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join(".dadoignore");
        if crate::project_store::linked(&path) {
            return Err(".dadoignore cannot be a link".into());
        }
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("Could not read .dadoignore: {e}")),
            Ok(m) if m.len() > 128 * 1024 => return Err(".dadoignore exceeds 128 KB".into()),
            Ok(_) => {}
        }
        let policy: Self = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Invalid .dadoignore: {e}"))?;
        policy.validate()?;
        Ok(policy)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.rules.len() > 512 {
            return Err(".dadoignore needs version 1 and at most 512 rules".into());
        }
        let mut seen = std::collections::HashSet::new();
        for rule in &self.rules {
            if rule.path.is_empty()
                || rule.path == "."
                || rule.path.len() > 1024
                || rule.path.contains(['\\', ':', '*', '?'])
                || rule.path.starts_with('/')
                || rule.path.ends_with('/')
                || rule
                    .path
                    .split('/')
                    .any(|p| p.is_empty() || p == "." || p == "..")
                || Path::new(&rule.path)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                || rule.reason.len() > 1000
                || !seen.insert(&rule.path)
            {
                return Err(format!("Invalid .dadoignore rule: {}", rule.path));
            }
        }
        Ok(())
    }
    pub fn level(&self, root: &Path, path: &Path) -> Level {
        let Ok(relative) = path.strip_prefix(root) else {
            return Level::Ignore;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        self.rules
            .iter()
            .filter(|r| relative == r.path || relative.starts_with(&format!("{}/", r.path)))
            .max_by_key(|r| r.path.len())
            .map(|r| r.level)
            .unwrap_or_else(|| {
                if relative.split('/').any(generated) {
                    Level::Summary
                } else {
                    Level::Include
                }
            })
    }
}
fn generated(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "node_modules"
            | "target"
            | "dist"
            | "build"
            | ".cache"
            | ".next"
            | ".nuxt"
            | ".wrangler"
            | "coverage"
            | "__pycache__"
            | ".pytest_cache"
            | ".venv"
            | "venv"
    )
}

/// Bounded breadth-first survey: never read file contents or walk known caches.
fn survey(root: &Path) -> Result<Vec<String>, String> {
    let mut pending = std::collections::VecDeque::from([(root.to_path_buf(), 0)]);
    let mut lines = Vec::new();
    let mut visited = 0;
    while let Some((dir, depth)) = pending.pop_front() {
        if visited >= 128 {
            break;
        }
        visited += 1;
        let mut entries = std::fs::read_dir(&dir)
            .map_err(|e| format!("Could not survey {}: {e}", dir.display()))?
            .take(257)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let capped = entries.len() > 256;
        entries.truncate(256);
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if crate::project_store::linked(&path) || matches!(name.as_str(), ".git" | ".dado") {
                continue;
            }
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if lines.len() < 512 {
                    lines.push(relative);
                }
                if depth < 2 && !generated(&name) && pending.len() < 128 {
                    pending.push_back((path, depth + 1));
                }
            }
        }
        if capped && lines.len() < 512 {
            lines.push(format!(
                "[listing capped at 256 entries: {}]",
                dir.strip_prefix(root).unwrap().display()
            ));
        }
    }
    Ok(lines)
}

pub async fn initialize(
    root: &Path,
    settings: &crate::user_settings::Settings,
) -> Result<(), String> {
    if root
        .join(".dadoignore")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        Policy::load(root)?;
        return Ok(());
    }
    let model = settings
        .small_model
        .as_ref()
        .filter(|s| !s.is_empty())
        .ok_or("Choose a small model in Settings to prepare .dadoignore")?;
    let scan_root = root.to_path_buf();
    let folders = tokio::task::spawn_blocking(move || survey(&scan_root))
        .await
        .map_err(|e| e.to_string())??;
    let client = crate::ai::Client::start();
    initialize_with_client(root, settings, model, &folders, client).await
}
async fn initialize_with_client(
    root: &Path,
    settings: &crate::user_settings::Settings,
    model: &str,
    folders: &[String],
    client: crate::ai::Client,
) -> Result<(), String> {
    client.send(json!({"action":"ai-project","root":root,"generation":1}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let request = uuid::Uuid::new_v4().to_string();
    let mut sent = false;
    let mut text = String::new();
    let schema = json!({"type":"object","additionalProperties":false,"required":["version","rules"],"properties":{"version":{"type":"integer","enum":[1]},"rules":{"type":"array","maxItems":512,"items":{"type":"object","additionalProperties":false,"required":["path","level","reason"],"properties":{"path":{"type":"string"},"level":{"type":"string","enum":["ignore","summary","include"]},"reason":{"type":"string"}}}}}});
    loop {
        while let Ok(event) = client.events.try_recv() {
            if event["kind"] == "state" && event["error"].is_string() {
                return Err(event["error"].as_str().unwrap().into());
            }
            if event["kind"] == "project" && !sent {
                sent = true;
                let prompt = format!(
                    "Classify project folders before full analysis. Return ONLY JSON matching the schema. Mark generated disposable output/caches ignore; dependencies, bulk assets, datasets, vendored code summary; authored source include. Summary means represent the folder without recursively scanning it, and inspect on demand. Uncertain folders stay include. Size alone is not a reason to ignore source. Use only exact project-relative folder paths from the survey, no globs. Rules inherit to descendants; most specific path wins. Keep rules sparse. Give each rule a brief factual reason. The survey is bounded and may be incomplete. Read only a few project manifests/README or .gitignore if needed using read-only tools, never scan the full project. Do not edit files. Folder survey:\n{}",
                    folders.join("\n")
                );
                client.send(json!({"action":"ai-send","root":root,"projectId":event["projectId"],"generation":event["generation"],"requestId":request,"chat":"ignore-background","mode":"inspect","model":model,"effort":settings.small_reasoning_effort,"text":prompt,"attachments":[],"history":[],"context":{},"outputSchema":schema}));
            }
            if event["requestId"] != request {
                continue;
            }
            match event["kind"].as_str() {
                Some("delta") => text.push_str(event["delta"].as_str().unwrap_or_default()),
                Some("message") => text = event["text"].as_str().unwrap_or(&text).to_string(),
                Some("completed") => {
                    if event["status"] != "completed" {
                        return Err(event["error"]
                            .as_str()
                            .unwrap_or("Folder classification failed")
                            .into());
                    }
                    let policy: Policy = serde_json::from_str(text.trim())
                        .map_err(|e| format!("Invalid folder classification: {e}"))?;
                    policy.validate()?;
                    for rule in &policy.rules {
                        if !folders.contains(&rule.path)
                            || !root.join(&rule.path).is_dir()
                            || crate::project_store::linked(&root.join(&rule.path))
                        {
                            return Err(format!(
                                "Folder classification references an unverified folder: {}",
                                rule.path
                            ));
                        }
                    }
                    // Never overwrite a file the user created while classification was running.
                    use std::io::Write;
                    let mut file = match std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(root.join(".dadoignore"))
                    {
                        Ok(file) => file,
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                            Policy::load(root)?;
                            return Ok(());
                        }
                        Err(e) => return Err(e.to_string()),
                    };
                    file.write_all(
                        serde_json::to_string_pretty(&policy)
                            .map_err(|e| e.to_string())?
                            .as_bytes(),
                    )
                    .map_err(|e| e.to_string())?;
                    return Ok(());
                }
                _ => {}
            }
            if text.len() > 128 * 1024 {
                return Err("Folder classification exceeds 128 KB".into());
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err("Folder classification timed out".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Optional background model protocol check; run explicitly after changes to folder classification"]
    fn background_classifier_saves_validated_rules_and_reuses_user_file() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("bulk")).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let settings = crate::user_settings::Settings {
            small_model: Some("fixture".into()),
            small_reasoning_effort: Some("low".into()),
            ..Default::default()
        };
        runtime
            .block_on(initialize_with_client(
                root.path(),
                &settings,
                "fixture",
                &["bulk".into()],
                crate::ai::Client::fixture(),
            ))
            .unwrap();
        assert_eq!(
            Policy::load(root.path())
                .unwrap()
                .level(root.path(), &root.path().join("bulk")),
            Level::Summary
        );
        let original = std::fs::read(root.path().join(".dadoignore")).unwrap();
        runtime
            .block_on(initialize(
                root.path(),
                &crate::user_settings::Settings::default(),
            ))
            .unwrap();
        assert_eq!(
            std::fs::read(root.path().join(".dadoignore")).unwrap(),
            original
        );
    }
    #[test]
    fn policy_is_shared_by_inventory_scene_search_and_snapshot() {
        let root = tempfile::tempdir().unwrap();
        for folder in ["bulk", "cache", "bulk/ours"] {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        for name in [
            "bulk/data.txt",
            "cache/output.txt",
            "bulk/ours/main.rs",
            "main.rs",
        ] {
            std::fs::write(root.path().join(name), "needle").unwrap();
        }
        std::fs::write(root.path().join(".env"), "needle secret").unwrap();
        let policy = Policy {
            version: 1,
            rules: vec![
                Rule {
                    path: "bulk".into(),
                    level: Level::Summary,
                    reason: "Bulk data".into(),
                },
                Rule {
                    path: "cache".into(),
                    level: Level::Ignore,
                    reason: "Cache".into(),
                },
                Rule {
                    path: "bulk/ours".into(),
                    level: Level::Include,
                    reason: "Source".into(),
                },
            ],
        };
        std::fs::write(
            root.path().join(".dadoignore"),
            serde_json::to_vec(&policy).unwrap(),
        )
        .unwrap();
        let inventory = crate::project_model::inventory(root.path()).unwrap();
        assert!(inventory.contains_key("bulk/"));
        assert!(inventory.contains_key("bulk/ours/main.rs"));
        assert!(!inventory.contains_key("bulk/data.txt"));
        assert!(!inventory.contains_key("cache/output.txt"));
        let scene = crate::tree::Tree::read_project(root.path(), root.path(), true);
        assert!(scene.nodes.iter().any(|n| n.path.ends_with("bulk")));
        assert!(!scene.nodes.iter().any(|n| n.path.ends_with("cache")));
        assert!(!scene.nodes.iter().any(|n| n.path.ends_with("data.txt")));
        let context = crate::agent::context::Context::new(root.path(), &json!([])).unwrap();
        let search = context
            .call("sde_search_text", &json!({"path":".","query":"needle"}))
            .unwrap();
        let paths: Vec<_> = search["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["path"].as_str().unwrap().replace('\\', "/"))
            .collect();
        assert!(paths.contains(&"main.rs".into()));
        assert!(paths.contains(&"bulk/ours/main.rs".into()));
        assert!(!paths.contains(&"bulk/data.txt".into()));
        assert!(
            context
                .call("sde_read_file", &json!({"path":"bulk/data.txt"}))
                .is_ok()
        );
        assert!(
            context
                .call("sde_read_file", &json!({"path":"cache/output.txt"}))
                .is_err()
        );
        assert!(
            context
                .call("sde_read_file", &json!({"path":".env"}))
                .is_err()
        );
        let snapshot = crate::agent::snapshot::Snapshot::create(
            root.path(),
            &uuid::Uuid::new_v4().to_string(),
            "policy-test",
            &json!([]),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(snapshot.work_root().join("main.rs").is_file());
        assert!(!snapshot.work_root().join("bulk/data.txt").exists());
        assert!(!snapshot.work_root().join("cache").exists());
    }
    #[test]
    #[ignore = "Optional 6,001-file stress check; run explicitly after changes to scan limits"]
    fn large_summary_folder_does_not_fill_inventory_or_scene() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("bulk")).unwrap();
        for i in 0..6001 {
            std::fs::write(root.path().join(format!("bulk/{i}.txt")), "x").unwrap();
        }
        assert!(crate::project_model::inventory(root.path()).is_err());
        std::fs::write(
            root.path().join(".dadoignore"),
            r#"{"version":1,"rules":[{"path":"bulk","level":"summary","reason":"Dataset"}]}"#,
        )
        .unwrap();
        let inventory = crate::project_model::inventory(root.path()).unwrap();
        assert_eq!(inventory.len(), 2);
        let tree = crate::tree::Tree::read_project(root.path(), root.path(), true);
        assert_eq!(tree.nodes.len(), 3);
        assert!(tree.notices.is_empty());
    }
    #[test]
    fn levels_inherit_without_matching_neighbor_names() {
        let policy = Policy {
            version: 1,
            rules: vec![
                Rule {
                    path: "vendor".into(),
                    level: Level::Summary,
                    reason: "Libraries".into(),
                },
                Rule {
                    path: "vendor/ours".into(),
                    level: Level::Include,
                    reason: "Source".into(),
                },
            ],
        };
        policy.validate().unwrap();
        let root = Path::new("project");
        assert_eq!(
            policy.level(root, &root.join("vendor/lib/a")),
            Level::Summary
        );
        assert_eq!(
            policy.level(root, &root.join("vendor/ours/a")),
            Level::Include
        );
        assert_eq!(policy.level(root, &root.join("vendor2/a")), Level::Include);
    }
    #[test]
    fn invalid_rules_and_saved_data_are_reported() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".dadoignore"), "broken").unwrap();
        assert!(Policy::load(root.path()).is_err());
        for path in ["../src", "/src", "src/../cache", ".", "src/*"] {
            assert!(
                Policy {
                    version: 1,
                    rules: vec![Rule {
                        path: path.into(),
                        level: Level::Ignore,
                        reason: String::new()
                    }]
                }
                .validate()
                .is_err()
            );
        }
    }
}
