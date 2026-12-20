#[cfg(target_os = "ios")]
#[tauri::command]
async fn company(app: tauri::AppHandle, action: String, name: String, text: String, key: String)
    -> Result<serde_json::Value, String>
{
    use tauri::Manager;
    use tauri_plugin_account_session::MobileSessionBridge;
    let bridge = app.state::<MobileSessionBridge<tauri::Wry>>();
    let args = serde_json::json!({
        "action": action, "name": name, "text": text, "key": key,
        "script": include_str!("../../src/site.js")
    });
    bridge.0.run_mobile_plugin_async::<serde_json::Value>("company", args)
        .await.map_err(|e| {
            let message = e.to_string();
            ["invalid","missing","storage","denied","conflict","network","limit","login","site"]
                .into_iter().find(|key| message.contains(*key)).unwrap_or("site").to_string()
        })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "ios")]
    let builder = builder.plugin(tauri_plugin_account_session::init())
        .invoke_handler(tauri::generate_handler![company]);
    builder.run(tauri::generate_context!()).expect("Sawti startup");
}
