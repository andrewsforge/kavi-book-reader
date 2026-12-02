//! Background imports retain their original book/scope across asynchronous I/O.

use crate::{book_backdrop::State, i18n::tr};
use dioxus::prelude::*;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(super) fn add_button(state: State, mut revision: Signal<u32>) -> Element {
    rsx! {
        button { class: "set-btn", onclick: move |_| {
            let Some(destination) = state.destination() else { return };
            if let Some(path) = rfd::FileDialog::new().add_filter(tr("settings.images_filter"),
                &["jpg", "jpeg", "png", "webp", "gif", "bmp"]).pick_file() {
                spawn(async move {
                    match tokio::task::spawn_blocking(move || crate::settings::import_background(&path)).await {
                        Ok(Some(saved)) => { state.imported(&destination, saved); revision.set(revision() + 1); }
                        Ok(None) | Err(_) => state.import_failed(&destination),
                    }
                });
            }
        }, {tr("settings.add")} }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(super) fn add_button(state: State, mut revision: Signal<u32>) -> Element {
    #[derive(serde::Deserialize)]
    struct PickedImage {
        name: String,
        data: String,
    }
    const PICK: &str = r"
var input=document.createElement('input'); input.type='file'; input.accept='image/*';
input.onchange=function(){
  var file=input.files&&input.files[0]; if(!file){dioxus.send('');return;}
  var reader=new FileReader();
  reader.onload=function(){dioxus.send(JSON.stringify({name:file.name,data:reader.result}));};
  reader.onerror=function(){dioxus.send('error');}; reader.readAsDataURL(file);
}; input.click();";
    rsx! {
        button { class: "set-btn", onclick: move |_| {
            let Some(destination) = state.destination() else { return };
            spawn(async move {
                use base64::Engine as _;
                let mut operation=document::eval(PICK);
                let Ok(reply)=operation.recv::<String>().await else { state.import_failed(&destination); return };
                if reply.is_empty() { return; }
                let Ok(image)=serde_json::from_str::<PickedImage>(&reply) else { state.import_failed(&destination); return };
                let Some((header, data))=image.data.split_once(";base64,") else { state.import_failed(&destination); return };
                if !header.starts_with("data:image/") { state.import_failed(&destination); return; }
                let Ok(bytes)=base64::engine::general_purpose::STANDARD.decode(data) else { state.import_failed(&destination); return };
                match tokio::task::spawn_blocking(move || crate::settings::save_background_bytes(&image.name, &bytes)).await {
                    Ok(Some(saved)) => { state.imported(&destination, saved); revision.set(revision()+1); }
                    Ok(None) | Err(_) => state.import_failed(&destination),
                }
            });
        }, {tr("settings.add")} }
    }
}
