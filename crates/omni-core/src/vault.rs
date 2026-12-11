//! Token vault backed by the OS keychain (macOS Keychain via Security.framework).
//!
//! Every token is one Keychain item: service = "dev.beascochea.grok-omni",
//! account = token name, secret = JSON {kind, value, base_url, header}.
//! The list of names is itself a Keychain item (account "__index__"), so
//! nothing about your tokens is ever written to disk in plaintext.
//! Inspect them in Keychain Access.app → search "grok-omni".

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

pub const SERVICE: &str = "dev.beascochea.grok-omni";
const INDEX: &str = "__index__";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenKind {
    /// `Authorization: Bearer <value>` (most REST APIs, GitHub PATs, xAI keys, ...)
    Bearer,
    /// Custom header: `<header>: <value>` (e.g. `X-Api-Key`)
    Header,
    /// `Cookie: <value>` for HTTP calls; also injected into the agent browser.
    Cookie,
    /// `?<header>=<value>` query parameter (header field holds the param name)
    Query,
    /// `Authorization: Basic base64(<value>)` where value is `user:password`
    Basic,
}

impl std::str::FromStr for TokenKind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "bearer" | "api-key" | "apikey" | "key" | "pat" => Self::Bearer,
            "header" => Self::Header,
            "cookie" | "session" => Self::Cookie,
            "query" => Self::Query,
            "basic" => Self::Basic,
            other => bail!("unknown token kind '{other}' (bearer|header|cookie|query|basic)"),
        })
    }
}

impl std::fmt::Display for TokenKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Bearer => "bearer",
            Self::Header => "header",
            Self::Cookie => "cookie",
            Self::Query => "query",
            Self::Basic => "basic",
        };
        f.write_str(s)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Token {
    pub name: String,
    pub kind: TokenKind,
    /// The secret itself.
    pub value: String,
    /// The only origin this token may be sent to, e.g. "https://api.github.com".
    /// `None` = any https host the agent is pointed at (not recommended).
    #[serde(default)]
    pub base_url: Option<String>,
    /// Header name (kind=header) or query-param name (kind=query).
    #[serde(default)]
    pub header: Option<String>,
    /// Free-form note shown in `token list` (never secret).
    #[serde(default)]
    pub note: Option<String>,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("value", &"<redacted>")
            .field("base_url", &self.base_url)
            .field("header", &self.header)
            .finish()
    }
}

/// Public, non-secret view of a token for listings / UIs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenInfo {
    pub name: String,
    pub kind: TokenKind,
    pub base_url: Option<String>,
    pub header: Option<String>,
    pub note: Option<String>,
    /// e.g. "sk-…a1b2"
    pub preview: String,
}

impl Token {
    pub fn info(&self) -> TokenInfo {
        TokenInfo {
            name: self.name.clone(),
            kind: self.kind,
            base_url: self.base_url.clone(),
            header: self.header.clone(),
            note: self.note.clone(),
            preview: preview(&self.value),
        }
    }

    /// True if this token may be sent to `target` (same scheme+host+port as base_url).
    pub fn allows(&self, target: &url::Url) -> bool {
        match &self.base_url {
            None => target.scheme() == "https",
            Some(b) => match url::Url::parse(b) {
                Ok(base) => {
                    base.scheme() == target.scheme()
                        && base.host_str() == target.host_str()
                        && base.port_or_known_default() == target.port_or_known_default()
                }
                Err(_) => false,
            },
        }
    }
}

pub fn preview(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= 8 {
        return "••••".into();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != INDEX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

#[derive(Default, Clone, Copy)]
pub struct Vault;

impl Vault {
    fn entry(account: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, account).map_err(|e| anyhow!("keychain: {e}"))
    }

    fn read(account: &str) -> Result<Option<String>> {
        match Self::entry(account)?.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(anyhow!("keychain read '{account}': {e}")),
        }
    }

    fn names() -> Result<Vec<String>> {
        Ok(match Self::read(INDEX)? {
            Some(s) => serde_json::from_str(&s).unwrap_or_default(),
            None => vec![],
        })
    }

    fn write_names(names: &[String]) -> Result<()> {
        let s = serde_json::to_string(names)?;
        Self::entry(INDEX)?
            .set_password(&s)
            .map_err(|e| anyhow!("keychain write index: {e}"))
    }

    pub fn set(token: &Token) -> Result<()> {
        if !valid_name(&token.name) {
            bail!("token name must be 1-64 chars of [A-Za-z0-9._-]");
        }
        if token.value.trim().is_empty() {
            bail!("token value is empty");
        }
        if let Some(b) = &token.base_url {
            url::Url::parse(b).with_context(|| format!("base_url '{b}' is not a valid URL"))?;
        }
        let json = serde_json::to_string(token)?;
        Self::entry(&token.name)?
            .set_password(&json)
            .map_err(|e| anyhow!("keychain write '{}': {e}", token.name))?;
        let mut names = Self::names()?;
        if !names.contains(&token.name) {
            names.push(token.name.clone());
            names.sort();
            Self::write_names(&names)?;
        }
        Ok(())
    }

    pub fn get(name: &str) -> Result<Option<Token>> {
        Ok(match Self::read(name)? {
            Some(s) => Some(serde_json::from_str(&s).with_context(|| format!("token '{name}' is corrupt"))?),
            None => None,
        })
    }

    pub fn require(name: &str) -> Result<Token> {
        Self::get(name)?.ok_or_else(|| {
            anyhow!("no token named '{name}'. Add it with: omni-agent token add {name}")
        })
    }

    pub fn list() -> Result<Vec<TokenInfo>> {
        let mut out = vec![];
        for n in Self::names()? {
            if let Some(t) = Self::get(&n)? {
                out.push(t.info());
            }
        }
        Ok(out)
    }

    pub fn delete(name: &str) -> Result<bool> {
        let existed = match Self::entry(name)?.delete_credential() {
            Ok(()) => true,
            Err(keyring::Error::NoEntry) => false,
            Err(e) => return Err(anyhow!("keychain delete '{name}': {e}")),
        };
        let mut names = Self::names()?;
        let before = names.len();
        names.retain(|n| n != name);
        if names.len() != before {
            Self::write_names(&names)?;
        }
        Ok(existed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tok(base: Option<&str>) -> Token {
        Token { name: "t".into(), kind: TokenKind::Bearer, value: "secret-value-123".into(),
            base_url: base.map(Into::into), header: None, note: None }
    }
    #[test]
    fn scope_check() {
        let t = tok(Some("https://api.github.com"));
        assert!(t.allows(&url::Url::parse("https://api.github.com/user").unwrap()));
        assert!(!t.allows(&url::Url::parse("https://evil.example/api.github.com").unwrap()));
        assert!(!t.allows(&url::Url::parse("http://api.github.com/user").unwrap()));
        let any = tok(None);
        assert!(any.allows(&url::Url::parse("https://x.com").unwrap()));
        assert!(!any.allows(&url::Url::parse("http://x.com").unwrap()));
    }
    #[test]
    fn redacts() {
        assert!(!format!("{:?}", tok(None)).contains("secret"));
        assert_eq!(preview("secret-value-123"), "sec…-123");
    }
}
