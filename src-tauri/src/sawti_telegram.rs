//! Dedicated, opt-in Bot API bridge for one company group. Never passes app
//! history, attachments, account cookies, or tool directives to/from Telegram.
use serde_json::{json, Value};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

pub const USERNAME: &str = "instinct_telegram_bot";
pub const MEMBER_ID: &str = "sawti-telegram-instinct";
const BASE: &str = "https://api.telegram.org";

pub fn company_group(name: &str) -> bool {
  name.trim().eq_ignore_ascii_case("Sawti Company")
}

pub struct Config {
  token: String,
  /// Pinned Instinct bot ID when known (legacy env config). `None` in the
  /// in-app token-only setup: the ID is resolved from Telegram's own
  /// sendMessage response to the hardcoded @instinct_telegram_bot username.
  bot_user_id: Option<i64>,
}

#[derive(Clone)]
struct RuntimeConfig {
  token: String,
}

fn runtime_config() -> &'static RwLock<Option<RuntimeConfig>> {
  static RUNTIME: OnceLock<RwLock<Option<RuntimeConfig>>> = OnceLock::new();
  RUNTIME.get_or_init(|| RwLock::new(None))
}

fn valid_token(token: &str) -> bool {
  let Some((id, secret)) = token.split_once(':') else { return false };
  !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && secret.len() >= 16
    && secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// In-app bridge settings: the bridge bot token is the only value the user
/// enters (never logged). The group is resolved by name and Instinct's bot
/// ID from Telegram's response, so neither is ever typed by hand.
/// Empty token clears the runtime config.
pub fn set_runtime_config(token: &str) -> Result<(), &'static str> {
  let mut guard = runtime_config().write().map_err(|_| "bridge config unavailable")?;
  if token.trim().is_empty() {
    *guard = None;
    return Ok(());
  }
  if !valid_token(token.trim()) {
    return Err("invalid Telegram bridge configuration");
  }
  *guard = Some(RuntimeConfig { token: token.trim().to_string() });
  Ok(())
}

impl Config {
  /// Auto-filled group: the bridge only ever serves the Sawti Company
  /// group, matched by name, so no internal group UUID is configured.
  pub fn for_group(group_id: &str, group_name: &str) -> Option<Self> {
    if !company_group(group_name) {
      return None;
    }
    if let Ok(guard) = runtime_config().read() {
      if let Some(cfg) = guard.as_ref() {
        return Some(Self { token: cfg.token.clone(), bot_user_id: None });
      }
    }
    if let Ok(pinned) = std::env::var("SAWTI_TELEGRAM_GROUP_ID") {
      if pinned.trim() != group_id {
        return None;
      }
    }
    let token = read_token()?;
    if !valid_token(&token) {
      return None;
    }
    let bridge_id: i64 = token.split(':').next()?.parse().ok()?;
    let bot_user_id = std::env::var("SAWTI_INSTINCT_TELEGRAM_USER_ID").ok()
      .and_then(|v| v.trim().parse::<i64>().ok())
      .filter(|id| *id > 0 && *id != bridge_id);
    Some(Self { token, bot_user_id })
  }
}

// The MAAM app also supports third-party CLI processes. Pass it a path,
// never a credential environment variable that would leak to those children.
#[cfg(unix)]
fn read_token() -> Option<String> {
  use std::io::Read as _;
  use std::os::unix::fs::PermissionsExt as _;
  let file = std::fs::File::open(std::env::var_os("SAWTI_TELEGRAM_SECRET_FILE")?).ok()?;
  let metadata = file.metadata().ok()?;
  if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
    return None;
  }
  let mut value = String::new();
  file.take(1024).read_to_string(&mut value).ok()?;
  Some(value.trim().to_owned())
}

#[cfg(not(unix))]
fn read_token() -> Option<String> {
  None // Do not assume Unix permission checks apply to Windows ACLs.
}

pub fn opted_in_text(raw: &str) -> Option<&str> {
  let input = raw.trim();
  let remainder = input.strip_prefix("/instinct")?;
  if !remainder.starts_with(char::is_whitespace) {
    return None;
  }
  let text = remainder.trim();
  (!text.is_empty() && text.encode_utf16().count() <= 4096).then_some(text)
}

fn reply_for(update: &Value, bot_id: i64, message_id: i64) -> Option<&str> {
  let message = &update["message"];
  if message["chat"]["type"].as_str()? != "private"
    || message["chat"]["id"].as_i64()? != bot_id
    || message["from"]["id"].as_i64()? != bot_id
    || message["from"]["is_bot"].as_bool()? != true
    || !message["from"]["username"].as_str()?.eq_ignore_ascii_case(USERNAME)
    || message["reply_to_message"]["message_id"].as_i64()? != message_id
    || message["forward_origin"].is_object()
  {
    return None;
  }
  let text = message["text"].as_str()?.trim();
  (!text.is_empty() && !text.contains('\0') && text.encode_utf16().count() <= 4096)
    .then_some(text)
}

async fn post(
  client: &reqwest::Client, cfg: &Config, method: &str, body: Value,
) -> Result<Value, &'static str> {
  let resp = client.post(format!("{BASE}/bot{}/{method}", cfg.token)).json(&body).send().await
    // reqwest errors can embed the bot token from the request URL.
    .map_err(|_| "Telegram connection not confirmed")?;
  if !resp.status().is_success() {
    return Err(match resp.status().as_u16() {
      400 | 403 => "Telegram rejected the request: check both bots' Bot-to-Bot Communication Mode",
      401 => "Telegram bridge credentials were refused",
      409 => "Telegram polling conflict: use a dedicated bridge bot without a webhook or second poller",
      429 => "Telegram is rate limiting the bridge",
      _ => "Telegram returned a service error",
    });
  }
  let response: Value = resp.json().await.map_err(|_| "Telegram response could not be verified")?;
  if response["ok"] != true {
    return Err("Telegram did not confirm the request");
  }
  Ok(response["result"].clone())
}

pub async fn request_reply(
  cfg: Config,
  text: &str,
  is_stopped: impl Fn() -> bool,
) -> Result<Option<String>, &'static str> {
  // One bridge bot is dedicated to this process. Serializing all sends prevents
  // two group turns from competing over getUpdates.
  static POLLER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
  let _guard = POLLER.lock().await;
  if is_stopped() {
    return Ok(None);
  }
  let client = crate::platform::new_reqwest_client_builder_with_alpn(true)
    .redirect(reqwest::redirect::Policy::none())
    .timeout(Duration::from_secs(30))
    .build().map_err(|_| "Telegram transport is unavailable")?;
  if let Some(pinned_id) = cfg.bot_user_id {
    let destination = post(&client, &cfg, "getChat", json!({
      "chat_id": pinned_id
    })).await?;
    if destination["id"].as_i64() != Some(pinned_id)
      || destination["type"].as_str() != Some("private")
      || !destination["username"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(USERNAME))
    {
      return Err("Telegram could not verify the private Instinct recipient before sending");
    }
  }
  if is_stopped() { return Ok(None); }
  let sent = post(&client, &cfg, "sendMessage", json!({
    "chat_id": format!("@{USERNAME}"),
    "text": text,
    "link_preview_options": {"is_disabled": true}
  })).await?;
  let message_id = sent["message_id"].as_i64().filter(|id| *id > 0)
    .ok_or("Telegram sent the request but did not return a valid message identifier")?;
  // Auto-filled bot ID: Telegram resolved the hardcoded @username itself;
  // take the numeric ID from its response and pin the reply to it.
  let bot_id = sent["chat"]["id"].as_i64().filter(|id| *id > 0)
    .ok_or("Telegram sent the request but did not identify the Instinct recipient")?;
  let bridge_id: i64 = cfg.token.split(':').next().and_then(|v| v.parse().ok())
    .ok_or("invalid Telegram bridge configuration")?;
  if bot_id == bridge_id
    || cfg.bot_user_id.is_some_and(|pinned| pinned != bot_id)
    || sent["chat"]["type"].as_str().is_some_and(|kind| kind != "private")
    || sent["chat"]["username"].as_str()
      .is_some_and(|name| !name.eq_ignore_ascii_case(USERNAME))
  {
    return Err("Telegram recipient does not match the Instinct bot");
  }

  let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
  let mut offset = 0;
  while tokio::time::Instant::now() < deadline {
    if is_stopped() { return Ok(None); }
    let batch = post(&client, &cfg, "getUpdates", json!({
      "offset": offset,
      "limit": 30,
      "timeout": 15,
      "allowed_updates": ["message"]
    })).await?;
    let updates = batch.as_array().ok_or("Telegram update list could not be verified")?;
    for update in updates {
      if let Some(next) = update["update_id"].as_i64().and_then(|id| id.checked_add(1)) {
        offset = offset.max(next);
      }
      if is_stopped() { return Ok(None); }
      if let Some(reply) = reply_for(update, bot_id, message_id) {
        return Ok(Some(reply.to_owned()));
      }
    }
  }
  Err("Telegram accepted the message, but no correlated reply was confirmed within 10 minutes")
}

#[cfg(test)]
mod tests {
  use super::*;

  fn fixture() -> Value {
    json!({"update_id":500,"message":{
      "chat":{"type":"private","id":42},
      "from":{"id":42,"is_bot":true,"username":"Instinct_Telegram_Bot"},
      "reply_to_message":{"message_id":22},"text":" réponse vérifiée "
    }})
  }

  #[test]
  fn opt_in_is_anchored_and_text_only() {
    assert_eq!(opted_in_text(" /instinct مرحبا "), Some("مرحبا"));
    for input in ["/instinct", "/instinctx hello", "send /instinct hello", "private"] {
      assert_eq!(opted_in_text(input), None);
    }
    assert_eq!(opted_in_text(&format!("/instinct {}", "🦊".repeat(2049))), None);
  }

  #[test]
  fn runtime_config_token_only_scopes_to_company_group() {
    assert!(set_runtime_config("123456:abcdefghijklmnop").is_ok());
    // Group auto-filled by name; the internal UUID is never configured.
    assert!(Config::for_group("any-uuid", "Sawti Company").is_some());
    assert!(Config::for_group("any-uuid", " sawti company ").is_some());
    assert!(Config::for_group("any-uuid", "Other group").is_none());
    assert!(set_runtime_config("bad").is_err());
    assert!(set_runtime_config("").is_ok());
    assert!(Config::for_group("any-uuid", "Sawti Company").is_none());
  }

  #[test]
  fn accepts_only_correlated_private_bot_reply() {
    assert_eq!(reply_for(&fixture(), 42, 22), Some("réponse vérifiée"));
    assert_eq!(reply_for(&fixture(), 43, 22), None);
    assert_eq!(reply_for(&fixture(), 42, 23), None);
    for (path, value) in [
      ("/message/chat/type", json!("group")),
      ("/message/from/is_bot", json!(false)),
      ("/message/from/username", json!("some_other_bot")),
      ("/message/reply_to_message", Value::Null),
      ("/message/text", json!("")),
    ] {
      let mut update = fixture();
      *update.pointer_mut(path).unwrap() = value;
      assert_eq!(reply_for(&update, 42, 22), None, "accepted {path}");
    }
  }
}
