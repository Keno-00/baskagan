use crate::{
    Status, Workbench,
    dadoignore::{Level, Policy},
    ui_controls::{Icon, UiButton},
};
use dioxus::prelude::*;
use std::path::{Path, PathBuf};

const PAGE_SIZE: usize = 100;
const ENTRY_LIMIT: usize = 100_000;

#[derive(Default)]
struct Page {
    files: Vec<PathBuf>,
    total: usize,
    capped: bool,
}
fn read_page(root: &Path, folder: &Path, query: &str, page: usize) -> Result<Page, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let relative = folder
        .strip_prefix(&root)
        .map_err(|_| "Folder is outside the project")?;
    let mut ancestor = root.clone();
    for part in relative.components() {
        ancestor.push(part);
        if crate::project_store::linked(&ancestor) {
            return Err("Folder cannot follow links".into());
        }
    }
    let policy = Policy::load(&root)?;
    if policy.level(&root, &folder) == Level::Ignore {
        return Err("Folder is marked ignore in .dadoignore".into());
    }
    let query = query.to_lowercase();
    let mut files = Vec::new();
    let mut capped = false;
    for (index, entry) in std::fs::read_dir(&folder)
        .map_err(|e| format!("Could not read folder: {e}"))?
        .enumerate()
    {
        if index >= ENTRY_LIMIT {
            capped = true;
            break;
        }
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if crate::project_store::linked(&path)
            || !entry.file_type().map_err(|e| e.to_string())?.is_file()
            || policy.level(&root, &path) == Level::Ignore
        {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .to_lowercase()
            .contains(&query)
        {
            files.push(path);
        }
    }
    files.sort_by_cached_key(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    let total = files.len();
    Ok(Page {
        files: files
            .into_iter()
            .skip(page.saturating_mul(PAGE_SIZE))
            .take(PAGE_SIZE)
            .collect(),
        total,
        capped,
    })
}

#[component]
pub fn FileBrowser(
    root: PathBuf,
    mut folder: Signal<Option<PathBuf>>,
    view: Signal<String>,
    revision: Signal<u64>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut page = use_signal(|| 0usize);
    let mut last_folder = use_signal(|| None::<PathBuf>);
    let mut status = use_context::<Status>();
    let mut workbench = use_context::<Workbench>();
    use_effect(move || {
        if let Some(path) = folder()
            && last_folder.peek().as_ref() != Some(&path)
        {
            last_folder.set(Some(path));
            query.set(String::new());
            page.set(0);
        }
    });
    let listing = use_resource(move || {
        let root = root.clone();
        let folder = if view() == "folders" { folder() } else { None };
        let query = query();
        let page = page();
        let _ = revision();
        async move {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            match folder {
                Some(folder) => {
                    tokio::task::spawn_blocking(move || read_page(&root, &folder, &query, page))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                None => Ok(Page::default()),
            }
        }
    });
    use_effect(move || {
        if folder().is_some() {
            let _ = document::eval(
                "requestAnimationFrame(()=>document.querySelector('.file-browser:not([hidden]) input')?.focus());",
            );
        }
    });
    use_effect(move || {
        let _ = page();
        let _ = query();
        let _ = document::eval(
            "const list=document.querySelector('.file-browser-list');if(list)list.scrollTop=0;",
        );
    });
    let mut close = move || {
        let path = folder
            .peek()
            .as_ref()
            .map(|p| format!("files:{}", p.display()));
        folder.set(None);
        let _ = document::eval(&format!(
            "window.dadoScene?.focusNode({});",
            serde_json::json!(path)
        ));
    };
    rsx! {
        style { {include_str!("file_browser.css")} }
        section {class:"project-model file-browser",hidden:folder().is_none() || view() != "folders",aria_label:"Folder files",
            onkeydown:move |event| {
                if event.key() == Key::Escape { event.prevent_default();event.stop_propagation(); close(); }
            },
            div {class:"concept-detail file-browser-detail",
                header {class:"file-browser-header",
                    span {class:"file-browser-name",{folder().as_ref().and_then(|p|p.file_name()).unwrap_or_default().to_string_lossy().into_owned()}}
                    UiButton {label:"Close files",icon:"close",class:"ui-icon-button",onpress:move |_|close()}
                }
                input {r#type:"search",class:"file-browser-search",aria_label:"Search files",placeholder:"Search files",value:"{query}",
                    oninput:move |event| {query.set(event.value());page.set(0);}}
                div {class:"file-browser-list",
                    if let Some(result) = listing.read().as_ref() {
                        match result {
                            Ok(result) => rsx! {
                                if result.files.is_empty() {p {class:"file-browser-empty","No files match"}}
                                for path in &result.files {
                                    button {key:"{path.display()}",r#type:"button",class:"file-browser-row",aria_label:path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                                        onmouseenter:{let path=path.clone();move |_|status.hint.set(Some(path.display().to_string()))},onmouseleave:move |_|status.hint.set(None),
                                        onfocus:{let path=path.clone();move |_|status.hint.set(Some(path.display().to_string()))},onblur:move |_|status.hint.set(None),
                                        onclick:{let path=path.clone();move |_| {
                                            workbench.selected_file.set(Some(path.clone()));workbench.shown.set(true);
                                            let _=document::eval(&format!("window.dadoWorkbench?.openFile({});",serde_json::json!(path)));
                                        }},
                                        Icon {name:"editor"}
                                        span {{path.file_name().unwrap_or_default().to_string_lossy().into_owned()}}
                                    }
                                }
                            },
                            Err(error) => rsx! {p {class:"file-browser-empty",role:"alert","{error}"}},
                        }
                    } else {p {class:"file-browser-empty","Reading files…"}}
                }
                if let Some(Ok(result))=listing.read().as_ref() {
                    footer {class:"file-browser-pages",
                        span {if result.total>0 {{format!("{}–{} / {}{}",(page()*PAGE_SIZE+1).min(result.total),((page()+1)*PAGE_SIZE).min(result.total),result.total,if result.capped { "+" } else { "" })}}}
                        UiButton {label:"Previous files",icon:"back",class:"ui-icon-button",disabled:page()==0,onpress:move |_|{page.with_mut(|p|*p=p.saturating_sub(1));}}
                        UiButton {label:"Next files",icon:"forward",class:"ui-icon-button",disabled:(page()+1)*PAGE_SIZE>=result.total,onpress:move |_|{page+=1;}}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_and_pages_reach_every_file_without_loading_contents() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..125 {
            std::fs::write(root.path().join(format!("source-{i:03}.rs")), "source").unwrap();
        }
        std::fs::write(root.path().join(".dadoignore"), r#"{"version":1,"rules":[{"path":"source-124.rs","level":"ignore","reason":"Fixture"}]}"#).unwrap();
        let first = read_page(root.path(), root.path(), "source", 0).unwrap();
        let next = read_page(root.path(), root.path(), "source", 1).unwrap();
        assert_eq!(first.files.len(), 100);
        assert_eq!(next.files.len(), 24);
        let found = read_page(root.path(), root.path(), "SOURCE-123", 0).unwrap();
        assert_eq!(found.files.len(), 1);
        assert!(found.files[0].ends_with("source-123.rs"));
        assert_eq!(
            read_page(root.path(), root.path(), "source-124", 0)
                .unwrap()
                .total,
            0
        );
    }
}
