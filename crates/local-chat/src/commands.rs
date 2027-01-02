use super::{Message, Server};
use futures_util::future::{AbortHandle, Abortable};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{ipc::Channel, State};

pub struct Chats {
    resolve: fn(&str) -> Result<Server, String>,
    requests: Mutex<HashMap<String, AbortHandle>>,
}

impl Chats {
    pub fn new(resolve: fn(&str) -> Result<Server, String>) -> Self {
        Self {
            resolve,
            requests: Mutex::default(),
        }
    }
}

#[tauri::command]
pub async fn local_models(chats: State<'_, Chats>, device: String) -> Result<Vec<Value>, String> {
    (chats.resolve)(&device)?.models().await
}

#[tauri::command]
pub async fn local_vision(
    chats: State<'_, Chats>,
    device: String,
    model: String,
) -> Result<bool, String> {
    (chats.resolve)(&device)?.vision(&model).await
}

#[tauri::command]
pub async fn local_reply(
    chats: State<'_, Chats>,
    device: String,
    model: String,
    messages: Vec<Message>,
    picture: Option<String>,
    spoken: Option<bool>,
    id: String,
    output: Channel<String>,
) -> Result<String, String> {
    let server = (chats.resolve)(&device)?;
    let (handle, registration) = AbortHandle::new_pair();
    {
        let mut requests = chats.requests.lock().unwrap();
        if requests.contains_key(&id) {
            return Err("Reply already in progress.".into());
        }
        requests.insert(id.clone(), handle);
    }
    let mut answer = String::new();
    let send = server.answer(&model, messages, picture, spoken.unwrap_or(false), |delta| {
        answer.push_str(&delta);
        let _ = output.send(delta);
    });
    let result = Abortable::new(send, registration).await;
    chats.requests.lock().unwrap().remove(&id);
    result.map_err(|_| "Reply stopped.".to_owned())??;
    Ok(answer)
}

#[tauri::command]
pub fn local_stop(chats: State<'_, Chats>, id: String) {
    if let Some(handle) = chats.requests.lock().unwrap().get(&id) {
        handle.abort();
    }
}
