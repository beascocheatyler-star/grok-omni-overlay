use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How the hotkey shows Grok.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Floating always-on-top window that loads grok.com (your SuperGrok login).
    #[default]
    Window,
    /// Open / focus grok.com in your browser instead.
    Browser,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "window" or "browser"
    pub mode: Mode,
    /// Global hotkeys. Accepts e.g. "Cmd+G", "Ctrl+G", "Cmd+Shift+Space", "Alt+G".
    pub hotkeys: Vec<String>,
    /// The page the overlay / browser opens.
    pub url: String,
    /// Browser for mode = "browser": "default", "Google Chrome", "Safari", "Arc",
    /// "Brave Browser", "Microsoft Edge", "Firefox".
    pub browser: String,
    pub always_on_top: bool,
    /// Hide the window when it loses focus (Spotlight-style).
    pub hide_on_blur: bool,
    /// Menu-bar-only app (no Dock icon).
    pub hide_dock_icon: bool,
    /// Launch at login.
    pub autostart: bool,
    /// "minimal" = transparent native title bar (draggable, traffic lights);
    /// "frameless" = no chrome at all.
    pub window_style: String,
    pub width: f64,
    pub height: f64,
    pub agent: AgentConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// OpenAI-compatible endpoint. https://docs.x.ai/docs/api-reference
    pub base_url: String,
    pub model: String,
    /// Keychain entry that holds the xAI API key.
    pub key_name: String,
    pub max_steps: u32,
    /// Ask before every action. Default false (autonomous).
    pub confirm: bool,
    /// Show the Playwright browser window.
    pub headed: bool,
    /// Extra instructions appended to the agent system prompt.
    pub extra_instructions: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Window,
            hotkeys: vec!["Cmd+G".into(), "Ctrl+G".into()],
            url: "https://grok.com".into(),
            browser: "default".into(),
            always_on_top: true,
            hide_on_blur: false,
            hide_dock_icon: true,
            autostart: false,
            window_style: "minimal".into(),
            width: 480.0,
            height: 760.0,
            agent: AgentConfig::default(),
        }
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.x.ai/v1".into(),
            model: "grok-4.7".into(),
            key_name: "xai".into(),
            max_steps: 40,
            confirm: false,
            headed: true,
            extra_instructions: String::new(),
        }
    }
}

pub const DEFAULT_TOML: &str = r#"# Grok Omni config  (~/.config/grok-omni/config.toml)
# Edit, then choose "Reload config" from the menu-bar icon (or restart the app).

# "window"  = floating always-on-top grok.com window (uses your SuperGrok login)
# "browser" = hotkey opens / focuses grok.com in your browser
mode = "window"

# Global hotkeys. Examples: "Cmd+G", "Ctrl+G", "Cmd+Shift+G", "Alt+Space"
hotkeys = ["Cmd+G", "Ctrl+G"]

url = "https://grok.com"

# For mode = "browser": "default", "Google Chrome", "Safari", "Arc",
# "Brave Browser", "Microsoft Edge", "Firefox"
browser = "default"

always_on_top = true
hide_on_blur = false
hide_dock_icon = true
autostart = false
window_style = "minimal"   # or "frameless"
width = 480
height = 760

[agent]
base_url = "https://api.x.ai/v1"
model = "grok-4.7"
key_name = "xai"        # Keychain entry holding your xAI API key
max_steps = 40
confirm = false         # true = ask before every action (same as --confirm)
headed = true           # show the automation browser window
extra_instructions = ""
"#;

impl Config {
    pub fn dir() -> PathBuf {
        if let Ok(d) = std::env::var("GROK_OMNI_CONFIG_DIR") {
            return PathBuf::from(d);
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("grok-omni")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.toml")
    }

    /// Load the config, writing the commented default file on first run.
    pub fn load() -> Result<Self> {
        let path = Self::path();
        if !path.exists() {
            std::fs::create_dir_all(Self::dir()).ok();
            std::fs::write(&path, DEFAULT_TOML)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&raw).with_context(|| format!("parsing {}", path.display()))
    }

    /// Load, falling back to defaults (and printing the error) if the file is broken.
    pub fn load_or_default() -> Self {
        match Self::load() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("grok-omni: config error, using defaults: {e:#}");
                Self::default()
            }
        }
    }

    /// Persist a single top-level key while keeping the user's comments.
    pub fn set_key(key: &str, toml_value: &str) -> Result<()> {
        let path = Self::path();
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|_| DEFAULT_TOML.to_string());
        let mut found = false;
        let mut in_table = false;
        let mut out = String::new();
        for line in raw.lines() {
            let t = line.trim_start();
            if t.starts_with('[') {
                in_table = true;
            }
            if !in_table && !found && t.starts_with(key) && t[key.len()..].trim_start().starts_with('=') {
                out.push_str(&format!("{key} = {toml_value}\n"));
                found = true;
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        if !found {
            out = format!("{key} = {toml_value}\n{out}");
        }
        std::fs::create_dir_all(Self::dir()).ok();
        std::fs::write(&path, out)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_toml_parses() {
        let c: Config = toml::from_str(DEFAULT_TOML).unwrap();
        assert_eq!(c.mode, Mode::Window);
        assert_eq!(c.hotkeys.len(), 2);
        assert_eq!(c.agent.model, "grok-4.7");
    }
}
