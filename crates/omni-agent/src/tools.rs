//! Tools exposed to Grok via function calling, and their executors.
//! Secrets never enter the model context: Grok names a token, the agent
//! attaches it, and only to the host the token is scoped to.

use crate::browser::Browser;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use omni_core::{Token, TokenKind, Vault};
use serde_json::{json, Value};
use std::path::PathBuf;

const MAX_BODY: usize = 20_000;

pub fn definitions() -> Value {
    json!([
      { "type": "function", "function": {
        "name": "list_tokens",
        "description": "List the names, kinds and allowed hosts of tokens in the user's Keychain vault. Values are never shown.",
        "parameters": { "type": "object", "properties": {} } } },
      { "type": "function", "function": {
        "name": "http_request",
        "description": "Make an HTTP(S) request, optionally authenticated with a named token from the vault (the agent attaches it; you never see the secret). Prefer this over the browser when the site has an API.",
        "parameters": { "type": "object", "properties": {
          "method": { "type": "string", "enum": ["GET","POST","PUT","PATCH","DELETE","HEAD"] },
          "url": { "type": "string" },
          "token": { "type": "string", "description": "Vault token name to authenticate with (optional)" },
          "headers": { "type": "object", "additionalProperties": { "type": "string" } },
          "json": { "description": "JSON body (object/array)" },
          "body": { "type": "string", "description": "Raw body (if not json)" }
        }, "required": ["method","url"] } } },
      { "type": "function", "function": {
        "name": "browser",
        "description": "Drive a real Chromium browser with the user's persistent profile (stays logged in). goto/click/press/scroll/back/wait/snapshot return the page URL, title, numbered interactive elements and visible text. Target elements by their [number] from the latest snapshot, or by a Playwright selector like 'text=Sign in' or 'css=#id'.",
        "parameters": { "type": "object", "properties": {
          "action": { "type": "string", "enum": ["goto","snapshot","click","fill","type","select","press","scroll","back","wait","eval","screenshot"] },
          "url": { "type": "string", "description": "for goto" },
          "target": { "type": "string", "description": "element number or selector for click/fill/type/select" },
          "text": { "type": "string", "description": "text for fill/type/select; pixels for scroll; ms for wait" },
          "key": { "type": "string", "description": "for press, e.g. Enter, Tab, Meta+A" },
          "script": { "type": "string", "description": "JS expression for eval" }
        }, "required": ["action"] } } },
      { "type": "function", "function": {
        "name": "browser_use_cookie",
        "description": "Load a cookie-kind vault token into the browser for that token's site, so browser actions are logged in.",
        "parameters": { "type": "object", "properties": { "token": { "type": "string" } }, "required": ["token"] } } },
      { "type": "function", "function": {
        "name": "read_file",
        "description": "Read a local text file (max 200 KB).",
        "parameters": { "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] } } },
      { "type": "function", "function": {
        "name": "save_file",
        "description": "Save text to a file under ~/OmniAgent/ (reports, drafts, extracted data).",
        "parameters": { "type": "object", "properties": {
          "name": { "type": "string", "description": "file name, e.g. report.md" },
          "content": { "type": "string" } }, "required": ["name","content"] } } },
      { "type": "function", "function": {
        "name": "finish",
        "description": "Call when the task is done (or impossible). Give the user a concise summary of what you did and the results.",
        "parameters": { "type": "object", "properties": { "summary": { "type": "string" } }, "required": ["summary"] } } }
    ])
}

/// Read-only tool calls never prompt in --confirm mode.
pub fn is_read_only(name: &str, args: &Value) -> bool {
    match name {
        "list_tokens" | "read_file" | "finish" => true,
        "http_request" => matches!(args["method"].as_str().unwrap_or("GET").to_ascii_uppercase().as_str(), "GET" | "HEAD"),
        "browser" => matches!(args["action"].as_str().unwrap_or(""), "snapshot" | "screenshot" | "wait" | "scroll"),
        _ => false,
    }
}

pub struct Ctx {
    pub http: reqwest::Client,
    pub browser: Option<Browser>,
    pub headed: bool,
    /// Tokens the user allowed for this run (empty = all vault tokens).
    pub allowed_tokens: Vec<String>,
    /// Secret values seen this run, scrubbed from anything returned to the model.
    pub secrets: Vec<String>,
}

impl Ctx {
    fn token(&mut self, name: &str) -> Result<Token> {
        if !self.allowed_tokens.is_empty() && !self.allowed_tokens.iter().any(|t| t == name) {
            bail!("token '{name}' was not enabled for this run (use --token {name})");
        }
        let t = Vault::require(name)?;
        if !self.secrets.contains(&t.value) {
            self.secrets.push(t.value.clone());
        }
        Ok(t)
    }

    pub fn scrub(&self, mut s: String) -> String {
        for sec in &self.secrets {
            if sec.len() >= 6 {
                s = s.replace(sec.as_str(), "<redacted>");
            }
        }
        s
    }

    async fn browser(&mut self) -> Result<&mut Browser> {
        if self.browser.is_none() {
            self.browser = Some(Browser::launch(self.headed).await?);
        }
        Ok(self.browser.as_mut().unwrap())
    }
}

pub async fn execute(ctx: &mut Ctx, name: &str, args: &Value) -> Result<String> {
    let out = match name {
        "list_tokens" => {
            let list = Vault::list()?;
            let list: Vec<_> = list
                .into_iter()
                .filter(|t| t.name != "xai")
                .filter(|t| ctx.allowed_tokens.is_empty() || ctx.allowed_tokens.contains(&t.name))
                .map(|t| json!({"name": t.name, "kind": t.kind.to_string(), "base_url": t.base_url, "note": t.note}))
                .collect();
            serde_json::to_string_pretty(&list)?
        }
        "http_request" => http_request(ctx, args).await?,
        "browser" => {
            let mut req = args.clone();
            if req["action"] == "screenshot" {
                req["path"] = json!(out_dir().join(format!("shot-{}.png", now())).to_string_lossy());
            }
            let r = ctx.browser().await?.call(req).await?;
            fmt_browser(&r)
        }
        "browser_use_cookie" => {
            let tname = args["token"].as_str().ok_or_else(|| anyhow!("token required"))?;
            let t = ctx.token(tname)?;
            if t.kind != TokenKind::Cookie {
                bail!("token '{tname}' is kind {} — only cookie tokens can be loaded into the browser", t.kind);
            }
            let base = t.base_url.clone().ok_or_else(|| anyhow!("cookie token '{tname}' needs a base_url (the site it belongs to)"))?;
            let host = url::Url::parse(&base)?.host_str().unwrap_or_default().to_string();
            let cookies: Vec<Value> = t
                .value
                .split(';')
                .filter_map(|kv| {
                    let (k, v) = kv.trim().split_once('=')?;
                    Some(json!({"name": k.trim(), "value": v.trim(), "domain": host, "path": "/", "secure": true}))
                })
                .collect();
            let r = ctx.browser().await?.call(json!({"action": "set_cookies", "cookies": cookies})).await?;
            r.as_str().unwrap_or("ok").to_string()
        }
        "read_file" => {
            let p = expand(args["path"].as_str().unwrap_or_default());
            let meta = std::fs::metadata(&p).with_context(|| format!("{}", p.display()))?;
            if meta.len() > 200_000 {
                bail!("file is {} bytes; max 200 KB", meta.len());
            }
            std::fs::read_to_string(&p)?
        }
        "save_file" => {
            let raw = args["name"].as_str().unwrap_or("output.txt");
            let fname: String = std::path::Path::new(raw)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "output.txt".into());
            let dir = out_dir();
            std::fs::create_dir_all(&dir)?;
            let p = dir.join(fname);
            std::fs::write(&p, args["content"].as_str().unwrap_or_default())?;
            format!("saved {}", p.display())
        }
        other => bail!("unknown tool {other}"),
    };
    Ok(ctx.scrub(out))
}

async fn http_request(ctx: &mut Ctx, args: &Value) -> Result<String> {
    let method = args["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
    let url_s = args["url"].as_str().ok_or_else(|| anyhow!("url required"))?;
    let mut url = url::Url::parse(url_s).with_context(|| format!("bad url {url_s}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("only http(s) URLs");
    }
    let token = match args["token"].as_str().filter(|s| !s.is_empty()) {
        Some(n) => Some(ctx.token(n)?),
        None => None,
    };
    if let Some(t) = &token {
        if !t.allows(&url) {
            bail!("refusing to send token '{}' to {} — it is scoped to {}", t.name, url.origin().ascii_serialization(), t.base_url.as_deref().unwrap_or("https only"));
        }
        if t.kind == TokenKind::Query {
            let p = t.header.clone().unwrap_or_else(|| "api_key".into());
            url.query_pairs_mut().append_pair(&p, &t.value);
        }
    }
    let m = reqwest::Method::from_bytes(method.as_bytes())?;
    let mut rb = ctx.http.request(m, url.clone());
    if let Some(h) = args["headers"].as_object() {
        for (k, v) in h {
            if let Some(v) = v.as_str() {
                rb = rb.header(k.as_str(), v);
            }
        }
    }
    if let Some(t) = &token {
        rb = match t.kind {
            TokenKind::Bearer => rb.bearer_auth(&t.value),
            TokenKind::Header => rb.header(t.header.as_deref().unwrap_or("X-Api-Key"), &t.value),
            TokenKind::Cookie => rb.header("Cookie", &t.value),
            TokenKind::Basic => rb.header(
                "Authorization",
                format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(&t.value)),
            ),
            TokenKind::Query => rb,
        };
    }
    if !args["json"].is_null() {
        rb = rb.json(&args["json"]);
    } else if let Some(b) = args["body"].as_str() {
        rb = rb.body(b.to_string());
    }
    let resp = rb.send().await.context("request failed")?;
    let status = resp.status();
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let link = resp.headers().get("link").and_then(|v| v.to_str().ok()).map(String::from);
    let mut body = resp.text().await.unwrap_or_default();
    if body.len() > MAX_BODY {
        let mut cut = MAX_BODY;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
        body.push_str("\n…[truncated]");
    }
    let mut out = format!("HTTP {status}  content-type: {ctype}\n");
    if let Some(l) = link {
        out.push_str(&format!("link: {l}\n"));
    }
    out.push('\n');
    out.push_str(&body);
    Ok(out)
}

fn fmt_browser(r: &Value) -> String {
    if let Some(s) = r.as_str() {
        return s.to_string();
    }
    format!(
        "URL: {}\nTITLE: {}\n\nELEMENTS:\n{}\n\nTEXT:\n{}",
        r["url"].as_str().unwrap_or(""),
        r["title"].as_str().unwrap_or(""),
        r["elements"].as_str().unwrap_or(""),
        r["text"].as_str().unwrap_or("")
    )
}

pub fn out_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("OmniAgent")
}

fn expand(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = dirs::home_dir() {
            return h.join(rest);
        }
    }
    PathBuf::from(p)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
