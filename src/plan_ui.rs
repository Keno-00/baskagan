use crate::{
    deliberation::{self, Implementation, Plan},
    ui_controls::UiButton,
};
use dioxus::prelude::*;
use serde_json::json;
use std::{path::PathBuf, time::Duration};

#[component]
pub fn PlanDetails(root: PathBuf, ready: Signal<bool>, view: Signal<String>) -> Element {
    let mut workbench = use_context::<crate::Workbench>();
    let mut plans = use_signal(|| Ok::<Plan, String>(Plan::default()));
    let mut selected = use_signal(|| None::<String>);
    let poll_root = root.clone();
    use_future(move || {
        let root = poll_root.clone();
        async move {
            loop {
                let path = root.clone();
                let next = tokio::task::spawn_blocking(move || deliberation::load(&path))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                if *plans.peek() != next {
                    plans.set(next);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    });
    let publish_root = root.clone();
    use_effect(move || {
        if ready() {
            if let Ok(plan) = plans() {
                let _ = document::eval(&format!(
                    "window.dadoScene?.setPlans({},{});",
                    json!(publish_root),
                    json!(plan)
                ));
            }
        }
    });
    let _ = view();
    let plan = plans();
    let item = plan
        .as_ref()
        .ok()
        .and_then(|p| selected().and_then(|id| p.items.iter().find(|i| i.id == id).cloned()));
    let hidden = item.is_none();
    let has_plans = plan.as_ref().is_ok_and(|p| !p.items.is_empty());
    fn state(plan: &Plan, id: &str) -> Implementation {
        let item = plan.items.iter().find(|i| i.id == id).unwrap();
        let children: Vec<_> = plan
            .items
            .iter()
            .filter(|i| i.parent.as_deref() == Some(id))
            .map(|i| state(plan, &i.id))
            .collect();
        if children.iter().all(|s| *s == item.implementation) {
            item.implementation
        } else {
            Implementation::Partial
        }
    }
    let implementation = item
        .as_ref()
        .and_then(|i| plan.as_ref().ok().map(|p| state(p, &i.id)))
        .unwrap_or_default();
    rsx! {
        section {class:"project-model plan-model",id:"plan-details",hidden,aria_label:"Planned work","data-has-plans":has_plans,
            onmounted:move |_|{spawn(async move {
                let mut bridge=document::eval("const host=document.getElementById('plan-details');const send=e=>dioxus.send(e.detail);window.addEventListener('dado-plan-select',send);const observer=new MutationObserver(()=>{if(!host.isConnected){window.removeEventListener('dado-plan-select',send);observer.disconnect();}});observer.observe(document.getElementById('main'),{childList:true,subtree:true});");
                while let Ok(event)=bridge.recv::<serde_json::Value>().await {selected.set(event["id"].as_str().map(str::to_string));}
            });},
            if let Some(item)=item {
                section {class:"concept-detail",aria_label:"Plan description","data-concept-id":format!("planned:{}",item.id),
                    div {class:"concept-detail-actions",
                        UiButton {label:"Discuss plan",icon:"comment",class:"ui-icon-button",onpress:{let item=item.clone();let root=root.clone();move |_|{
                            let _=document::eval(&format!("window.dadoComments?.begin({{source:'Systems',kind:'comment',folder:{},conceptId:{},quote:{},from:0,to:0}},document.querySelector('#plan-details .concept-detail').getBoundingClientRect());",json!(root),json!(format!("model-planned:{}",item.id)),json!(item.goal)));
                        }}}
                        UiButton {label:"Close plan",icon:"close",class:"ui-icon-button",onpress:move |_|selected.set(None)}
                    }
                    div {class:"concept-detail-content",
                        p {class:"plan-name","{item.name}"}
                        p {class:"plan-state",match implementation {Implementation::Empty=>"Not implemented",Implementation::Partial=>"Partly implemented",Implementation::Complete=>"Fully implemented"}}
                        p {class:"concept-description","{item.goal}"}
                        if !item.open.is_empty() {p {"Still open"} ul {for question in &item.open {li {"{question}"}}}}
                        if let Some(path)=&item.path {
                            if root.join(path).is_file() {
                                div {class:"concept-sources",button {r#type:"button",onclick:{let path=root.join(path);move |_|{workbench.shown.set(true);workbench.selected_file.set(Some(path.clone()));let _=document::eval(&format!("window.dadoWorkbench?.openFile({});",json!(path)));}},"{path}"}}
                            }else{p {class:"plan-path","{path}"}}
                        }
                        if !item.provenance.is_empty() {
                            details {class:"plan-discussion",summary {"Discussion"}
                                for evidence in &item.provenance {
                                    if !evidence.text.is_empty(){p {"{evidence.text}"}}
                                    for comment in &evidence.comments {
                                        blockquote {{comment["quote"].as_str().unwrap_or_default()}}
                                        p {{comment["text"].as_str().unwrap_or_default()}}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Err(error)=plan {p {class:"plan-load-error",role:"status","{error}"}}
    }
}
