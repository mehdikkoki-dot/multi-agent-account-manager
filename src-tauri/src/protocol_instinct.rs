//! Instinct (app.instinct.com) group-chat protocol adapter.
//!
//! The Instinct web client is a React/Relay SPA talking GraphQL to
//! `https://api.instinct.com/-/api` with persisted queries (doc_id), and
//! authenticates with session cookies set after phone-code / passkey login.
//! There is no public API, so the exact persisted-query doc_id and variable
//! names for the send-message mutation can only be learned from a live,
//! logged-in network capture. Until that capture exists this adapter is
//! config-driven: drop `instinct_protocol.json` into the account profile dir
//! (next to the other per-account protocol state files) with the captured
//! values and the adapter works without a rebuild:
//!
//! ```json
//! {
//!   "endpoint": "https://api.instinct.com/-/api",
//!   "docId": "<captured persisted-query id>",
//!   "query": null,
//!   "operationName": "<captured operation name>",
//!   "variablesTemplate": { "input": { "chatId": "{{chat_id}}", "text": "{{prompt}}" } },
//!   "extraHeaders": {}
//! }
//! ```
//!
//! `variablesTemplate` is arbitrary JSON; the string placeholders
//! `{{prompt}}`, `{{chat_id}}` and `{{client_message_id}}` are substituted
//! recursively. Either `docId` (persisted query) or `query` (raw GraphQL)
//! must be present. Without the config file the adapter returns
//! `FallbackWebView` with an explicit message instead of silently routing
//! Instinct members through the Muse protocol (the previous behaviour).

use crate::protocol_client::{
  build_protocol_http_client, extract_markdown_media, format_reqwest_error, DirectUploadAttachment,
  ProtocolOutcome, ProtocolReply, CHROME_UA,
};
use reqwest::header::{
  HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE, COOKIE, ORIGIN, REFERER, USER_AGENT,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

pub const INSTINCT_APP_URL: &str = "https://app.instinct.com/";
pub const INSTINCT_API_URL: &str = "https://api.instinct.com/-/api";
pub const INSTINCT_PROTOCOL_CONFIG_FILE: &str = "instinct_protocol.json";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstinctProtocolConfig {
  pub endpoint: Option<String>,
  pub doc_id: Option<String>,
  pub query: Option<String>,
  pub operation_name: Option<String>,
  pub variables_template: Option<Value>,
  pub extra_headers: HashMap<String, String>,
}

impl InstinctProtocolConfig {
  pub fn is_configured(&self) -> bool {
    self
      .doc_id
      .as_deref()
      .is_some_and(|v| !v.trim().is_empty())
      || self.query.as_deref().is_some_and(|v| !v.trim().is_empty())
  }

  fn endpoint(&self) -> String {
    self
      .endpoint
      .as_deref()
      .map(str::trim)
      .filter(|v| !v.is_empty())
      .unwrap_or(INSTINCT_API_URL)
      .to_string()
  }
}

pub fn load_protocol_config(profile_dir: &Path) -> Option<InstinctProtocolConfig> {
  let raw = std::fs::read_to_string(profile_dir.join(INSTINCT_PROTOCOL_CONFIG_FILE)).ok()?;
  serde_json::from_str(&raw).ok()
}

/// Any non-empty cookie header counts for now: the exact Instinct session
/// cookie name is part of what the live capture must confirm, so we do not
/// hard-fail on a guessed name (unlike Gemini's `__Secure-1PSID`).
pub fn has_instinct_auth_cookie(cookie_header: &str) -> bool {
  cookie_header
    .split(';')
    .any(|part| part.trim().split_once('=').is_some_and(|(k, v)| {
      !k.trim().is_empty() && !v.trim().trim_matches('"').is_empty()
    }))
}

/// Thread binding is stored as the Instinct chat URL; the chat id is its
/// last non-empty path segment (e.g. https://app.instinct.com/chat/<id>).
pub fn parse_chat_id(thread_url: Option<&str>) -> Option<String> {
  let raw = thread_url?.trim();
  if raw.is_empty() {
    return None;
  }
  let parsed = url::Url::parse(raw).ok()?;
  if !parsed
    .host_str()
    .is_some_and(|h| h == "instinct.com" || h.ends_with(".instinct.com"))
  {
    return None;
  }
  parsed
    .path_segments()?
    .rev()
    .find(|seg| !seg.trim().is_empty())
    .map(|seg| seg.trim().to_string())
    .filter(|seg| seg != "chat" && seg != "chats")
}

pub fn format_thread_url(chat_id: &str) -> Option<String> {
  let clean = chat_id.trim();
  if clean.is_empty() {
    return None;
  }
  Some(format!("https://app.instinct.com/chat/{clean}"))
}

fn substitute_placeholders(value: &Value, prompt: &str, chat_id: &str, client_id: &str) -> Value {
  match value {
    Value::String(s) => Value::String(
      s.replace("{{prompt}}", prompt)
        .replace("{{chat_id}}", chat_id)
        .replace("{{client_message_id}}", client_id),
    ),
    Value::Array(items) => Value::Array(
      items
        .iter()
        .map(|item| substitute_placeholders(item, prompt, chat_id, client_id))
        .collect(),
    ),
    Value::Object(map) => Value::Object(
      map
        .iter()
        .map(|(k, v)| {
          (
            k.clone(),
            substitute_placeholders(v, prompt, chat_id, client_id),
          )
        })
        .collect(),
    ),
    other => other.clone(),
  }
}

pub fn build_graphql_body(
  config: &InstinctProtocolConfig,
  prompt: &str,
  chat_id: Option<&str>,
  client_message_id: &str,
) -> Value {
  let template = config
    .variables_template
    .clone()
    .unwrap_or_else(|| json!({ "input": { "chatId": "{{chat_id}}", "text": "{{prompt}}" } }));
  let variables = substitute_placeholders(
    &template,
    prompt,
    chat_id.unwrap_or_default(),
    client_message_id,
  );
  let mut body = serde_json::Map::new();
  if let Some(doc_id) = config.doc_id.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
    body.insert("doc_id".to_string(), json!(doc_id));
  }
  if let Some(query) = config.query.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
    body.insert("query".to_string(), json!(query));
  }
  if let Some(name) = config
    .operation_name
    .as_deref()
    .map(str::trim)
    .filter(|v| !v.is_empty())
  {
    body.insert("operationName".to_string(), json!(name));
  }
  body.insert("variables".to_string(), variables);
  Value::Object(body)
}

/// Recursively collect assistant text from a GraphQL/Relay payload. Relay
/// responses nest message bodies under varying field names, so accept the
/// common text-bearing keys and keep the longest candidate per node.
pub fn extract_reply_text(value: &Value) -> Option<String> {
  const TEXT_KEYS: [&str; 6] = ["text", "body", "content", "message", "markdown", "value"];
  let mut best: Option<String> = None;
  fn walk(value: &Value, best: &mut Option<String>) {
    match value {
      Value::Object(map) => {
        let role_is_user = map
          .get("role")
          .and_then(Value::as_str)
          .is_some_and(|r| r.eq_ignore_ascii_case("user") || r.eq_ignore_ascii_case("human"));
        if !role_is_user {
          for key in TEXT_KEYS {
            if let Some(text) = map.get(key).and_then(Value::as_str) {
              let clean = text.trim();
              if !clean.is_empty()
                && best.as_deref().is_none_or(|cur| clean.len() > cur.len())
              {
                *best = Some(clean.to_string());
              }
            }
          }
        }
        for child in map.values() {
          walk(child, best);
        }
      }
      Value::Array(items) => {
        for item in items {
          walk(item, best);
        }
      }
      _ => {}
    }
  }
  walk(value, &mut best);
  best
}

/// Find a chat/thread id anywhere in the payload (`chatId`, `threadId`,
/// or a nested `chat: { id }` / `thread: { id }`).
pub fn extract_chat_id(value: &Value) -> Option<String> {
  fn walk(value: &Value) -> Option<String> {
    match value {
      Value::Object(map) => {
        for key in ["chatId", "threadId", "conversationId"] {
          if let Some(id) = map.get(key).and_then(Value::as_str) {
            if !id.trim().is_empty() {
              return Some(id.trim().to_string());
            }
          }
        }
        for key in ["chat", "thread", "conversation"] {
          if let Some(id) = map
            .get(key)
            .and_then(|v| v.get("id"))
            .and_then(Value::as_str)
          {
            if !id.trim().is_empty() {
              return Some(id.trim().to_string());
            }
          }
        }
        map.values().find_map(walk)
      }
      Value::Array(items) => items.iter().find_map(walk),
      _ => None,
    }
  }
  walk(value)
}

fn graphql_error_message(value: &Value) -> Option<String> {
  value
    .get("errors")
    .and_then(Value::as_array)
    .and_then(|errors| errors.first())
    .and_then(|err| err.get("message"))
    .and_then(Value::as_str)
    .map(|m| m.trim().to_string())
    .filter(|m| !m.is_empty())
}

/// Parse a response body that may be plain JSON, NDJSON, or SSE
/// (`data: {...}` lines, as Relay/GraphQL subscriptions emit). Returns the
/// last payload carrying reply text, plus any chat id seen.
pub fn parse_response_body(raw: &str) -> (Option<String>, Option<String>, Option<String>) {
  let mut text: Option<String> = None;
  let mut chat_id: Option<String> = None;
  let mut error: Option<String> = None;
  let mut consider = |value: &Value| {
    if let Some(found) = extract_reply_text(value) {
      text = Some(found);
    }
    if chat_id.is_none() {
      chat_id = extract_chat_id(value);
    }
    if error.is_none() {
      error = graphql_error_message(value);
    }
  };
  if let Ok(value) = serde_json::from_str::<Value>(raw.trim()) {
    consider(&value);
    return (text, chat_id, error);
  }
  for line in raw.lines() {
    let line = line.trim().trim_start_matches("data:").trim();
    if line.is_empty() || line == "[DONE]" {
      continue;
    }
    if let Ok(value) = serde_json::from_str::<Value>(line) {
      consider(&value);
    }
  }
  (text, chat_id, error)
}

#[allow(clippy::too_many_arguments)]
pub async fn send_and_stream_reply(
  profile_dir: &Path,
  _account_uuid: &str,
  proxy_url: Option<&url::Url>,
  cookie_header: &str,
  prompt: &str,
  attachments: &[DirectUploadAttachment],
  bound_thread_url: Option<&str>,
  progress_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
) -> ProtocolOutcome<ProtocolReply> {
  if !has_instinct_auth_cookie(cookie_header) {
    return ProtocolOutcome::NeedsAuth(
      "未读取到 Instinct 登录 Cookie，请先在账号页登录 Instinct".to_string(),
    );
  }
  let Some(config) = load_protocol_config(profile_dir).filter(|c| c.is_configured()) else {
    return ProtocolOutcome::FallbackWebView(format!(
      "Instinct 协议适配器尚未完成真机抓包配置：登录后抓取发送消息的 GraphQL 请求，\
       将 doc_id 与 variables 模板写入账号目录 {INSTINCT_PROTOCOL_CONFIG_FILE} 后即可直连"
    ));
  };

  let client = match build_protocol_http_client(proxy_url, 150) {
    Ok(c) => c,
    Err(err) => return ProtocolOutcome::FallbackWebView(err),
  };

  // Attachments: extracted document text is inlined like the Gemini
  // adapter; binary upload needs the captured upload mutation, so fail
  // loudly instead of silently dropping files.
  let mut text_blocks = Vec::new();
  for att in attachments {
    if let Some(clean) = att.extracted_text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
      text_blocks.push(format!("[附件 {} 内容]\n{}", att.name, clean));
    } else {
      return ProtocolOutcome::FallbackWebView(format!(
        "Instinct 附件上传尚未抓包适配（{}），请先发送纯文本",
        att.name
      ));
    }
  }
  let effective_prompt = if text_blocks.is_empty() {
    prompt.to_string()
  } else if prompt.trim().is_empty() {
    text_blocks.join("\n\n")
  } else {
    format!("{}\n\n{}", prompt.trim(), text_blocks.join("\n\n"))
  };

  let chat_id = parse_chat_id(bound_thread_url);
  let client_message_id = uuid::Uuid::new_v4().to_string();
  let body = build_graphql_body(
    &config,
    &effective_prompt,
    chat_id.as_deref(),
    &client_message_id,
  );

  let mut headers = HeaderMap::new();
  headers.insert(USER_AGENT, HeaderValue::from_static(CHROME_UA));
  headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
  headers.insert(
    ACCEPT,
    HeaderValue::from_static("application/json, text/event-stream"),
  );
  headers.insert(ORIGIN, HeaderValue::from_static("https://app.instinct.com"));
  headers.insert(REFERER, HeaderValue::from_static(INSTINCT_APP_URL));
  if let Ok(v) = HeaderValue::from_str(cookie_header) {
    headers.insert(COOKIE, v);
  }
  for (name, value) in &config.extra_headers {
    if let (Ok(n), Ok(v)) = (
      HeaderName::from_bytes(name.as_bytes()),
      HeaderValue::from_str(value),
    ) {
      headers.insert(n, v);
    }
  }

  let mut resp = match client
    .post(config.endpoint())
    .headers(headers)
    .json(&body)
    .send()
    .await
  {
    Ok(r) => r,
    Err(err) => {
      return ProtocolOutcome::FallbackWebView(format!(
        "发送 Instinct 请求失败: {}",
        format_reqwest_error(&err)
      ));
    }
  };

  let status = resp.status().as_u16();
  let final_url = resp.url().to_string();
  if status == 401 || status == 403 || final_url.contains("/login") {
    return ProtocolOutcome::NeedsAuth(
      "Instinct 登录态已失效，请在账号页重新登录".to_string(),
    );
  }
  if status == 429 {
    return ProtocolOutcome::FallbackWebView(
      "Instinct 触发限流 (HTTP 429)，请稍后再试".to_string(),
    );
  }

  // Stream chunks so group progress updates like the other adapters.
  let mut raw = String::new();
  loop {
    match resp.chunk().await {
      Ok(Some(chunk)) => {
        raw.push_str(&String::from_utf8_lossy(&chunk));
        if let Some(tx) = &progress_tx {
          if let (Some(partial), _, _) = parse_response_body(&raw) {
            let _ = tx.send(partial);
          }
        }
      }
      Ok(None) => break,
      Err(err) => {
        return ProtocolOutcome::FallbackWebView(format!(
          "读取 Instinct 回复失败: {}",
          format_reqwest_error(&err)
        ));
      }
    }
  }

  if !(200..300).contains(&status) {
    return ProtocolOutcome::FallbackWebView(format!(
      "Instinct 接口返回 HTTP {status}: {}",
      raw.chars().take(300).collect::<String>()
    ));
  }

  let (text, found_chat_id, error) = parse_response_body(&raw);
  match text {
    Some(text) if !text.trim().is_empty() => {
      let media = extract_markdown_media(&text);
      ProtocolOutcome::Ok(ProtocolReply {
        text,
        media,
        thread_url: found_chat_id
          .as_deref()
          .and_then(format_thread_url)
          .or_else(|| bound_thread_url.map(str::to_string)),
      })
    }
    _ => ProtocolOutcome::FallbackWebView(
      error
        .map(|e| format!("Instinct 接口错误: {e}"))
        .unwrap_or_else(|| {
          "Instinct 回复为空或格式未识别，需对照真机抓包调整解析".to_string()
        }),
    ),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parse_chat_id_from_thread_url() {
    assert_eq!(
      parse_chat_id(Some("https://app.instinct.com/chat/abc123")).as_deref(),
      Some("abc123")
    );
    assert_eq!(parse_chat_id(Some("https://app.instinct.com/chat")), None);
    assert_eq!(parse_chat_id(Some("https://example.com/chat/abc")), None);
    assert_eq!(parse_chat_id(None), None);
  }

  #[test]
  fn build_body_substitutes_placeholders() {
    let config = InstinctProtocolConfig {
      doc_id: Some("12345".to_string()),
      variables_template: Some(json!({ "input": { "chatId": "{{chat_id}}", "text": "{{prompt}}" } })),
      ..Default::default()
    };
    let body = build_graphql_body(&config, "hello", Some("c1"), "m1");
    assert_eq!(body["doc_id"], json!("12345"));
    assert_eq!(body["variables"]["input"]["chatId"], json!("c1"));
    assert_eq!(body["variables"]["input"]["text"], json!("hello"));
  }

  #[test]
  fn parse_sse_body_keeps_last_text() {
    let raw = "data: {\"data\":{\"send\":{\"chatId\":\"c9\",\"message\":{\"role\":\"assistant\",\"text\":\"par\"}}}}\n\
               data: {\"data\":{\"send\":{\"message\":{\"role\":\"assistant\",\"text\":\"partial reply done\"}}}}\n\
               data: [DONE]\n";
    let (text, chat_id, error) = parse_response_body(raw);
    assert_eq!(text.as_deref(), Some("partial reply done"));
    assert_eq!(chat_id.as_deref(), Some("c9"));
    assert!(error.is_none());
  }

  #[test]
  fn user_role_text_is_ignored() {
    let value = json!({ "data": { "m": { "role": "user", "text": "my prompt" } } });
    assert_eq!(extract_reply_text(&value), None);
  }
}
