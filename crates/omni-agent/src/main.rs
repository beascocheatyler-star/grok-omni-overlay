//! omni-agent — give it a task (and optionally a token name); Grok does the rest.
//!
//!   omni-agent "check my open GitHub PRs and summarize review comments" --token github
//!   omni-agent token add github --kind bearer --base-url https://api.github.com
//!   omni-agent key set

mod agent;
mod browser;
mod llm;
mod tools;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use omni_core::{Config, Token, TokenKind, Vault};
use std::io::{IsTerminal, Read};

#[derive(Parser)]
#[command(name = "omni-agent", version, about = "Autonomous Grok web agent with Keychain tokens", long_about = None)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a task (also the default: `omni-agent "do X"`)
    Run {
        /// What to do, in plain English
        #[arg(required = true, num_args = 1..)]
        task: Vec<String>,
        /// Token name(s) the agent may use (repeatable). Default: all tokens in the vault.
        #[arg(short, long = "token")]
        tokens: Vec<String>,
        /// Starting site / URL
        #[arg(short, long)]
        site: Option<String>,
        /// Ask before each non-read-only action
        #[arg(long, conflicts_with = "yolo")]
        confirm: bool,
        /// Fully autonomous, no questions (default)
        #[arg(long)]
        yolo: bool,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        max_steps: Option<u32>,
        /// Run the automation browser hidden
        #[arg(long)]
        headless: bool,
        /// Print full tool results
        #[arg(short, long)]
        verbose: bool,
    },
    /// Manage tokens in the macOS Keychain
    Token {
        #[command(subcommand)]
        cmd: TokenCmd,
    },
    /// Manage the xAI API key (stored as the Keychain token "xai")
    Key {
        #[command(subcommand)]
        cmd: KeyCmd,
    },
    /// List models your xAI key can use
    Models,
    /// Check that everything is installed and configured
    Doctor,
    /// Print the config file path (creates it with defaults if missing)
    Config,
}

#[derive(Subcommand)]
enum TokenCmd {
    /// Add or replace a token. The value is read from a hidden prompt or stdin.
    Add {
        name: String,
        /// bearer | header | cookie | query | basic
        #[arg(short, long, default_value = "bearer")]
        kind: String,
        /// Only send this token to this origin, e.g. https://api.github.com (strongly recommended)
        #[arg(short, long)]
        base_url: Option<String>,
        /// Header name (kind=header, default X-Api-Key) or query param (kind=query)
        #[arg(long)]
        header: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// List token names (never values)
    List,
    /// Delete a token
    Rm { name: String },
}

#[derive(Subcommand)]
enum KeyCmd {
    /// Store your xAI API key (from https://console.x.ai)
    Set,
    /// Show whether a key is stored
    Status,
    /// Remove the key
    Rm,
}

const SUBCOMMANDS: &[&str] = &["run", "token", "key", "models", "doctor", "config", "help"];

fn main() -> Result<()> {
    // `omni-agent "task ..." [flags]`  ==>  `omni-agent run "task ..." [flags]`
    let mut argv: Vec<String> = std::env::args().collect();
    if argv.len() > 1 && !argv[1].starts_with('-') && !SUBCOMMANDS.contains(&argv[1].as_str()) {
        argv.insert(1, "run".into());
    }
    let cli = Cli::parse_from(argv);
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(real_main(cli))
}

async fn real_main(cli: Cli) -> Result<()> {
    let cfg = Config::load_or_default();
    match cli.cmd {
        Cmd::Run { task, tokens, site, confirm, yolo: _, model, max_steps, headless, verbose } => {
            let llm = make_llm(&cfg, model)?;
            for t in &tokens {
                Vault::require(t)?; // fail fast on typos
            }
            eprintln!("\x1b[1mOMNI\x1b[0m · model {} · {}", llm.model, if confirm || cfg.agent.confirm { "confirm mode" } else { "autonomous" });
            let summary = agent::run(&llm, agent::RunOpts {
                task: task.join(" "),
                site,
                tokens,
                confirm: confirm || cfg.agent.confirm,
                max_steps: max_steps.unwrap_or(cfg.agent.max_steps),
                headed: cfg.agent.headed && !headless,
                extra_instructions: cfg.agent.extra_instructions.clone(),
                verbose,
            })
            .await?;
            println!("\n{summary}");
        }
        Cmd::Token { cmd } => match cmd {
            TokenCmd::Add { name, kind, base_url, header, note } => {
                let kind: TokenKind = kind.parse()?;
                if base_url.is_none() {
                    eprintln!("warning: no --base-url; this token may be sent to any https host the agent chooses.");
                }
                let value = read_secret(&format!("Value for '{name}' (hidden): "))?;
                Vault::set(&Token { name: name.clone(), kind, value, base_url, header, note })?;
                println!("saved '{name}' to macOS Keychain (service {})", omni_core::vault::SERVICE);
            }
            TokenCmd::List => {
                let list = Vault::list()?;
                if list.is_empty() {
                    println!("no tokens yet — add one: omni-agent token add <name> --base-url https://api.example.com");
                }
                for t in list {
                    println!("{:<20} {:<7} {:<34} {}{}", t.name, t.kind.to_string(), t.base_url.unwrap_or_else(|| "(any https)".into()), t.preview,
                        t.note.map(|n| format!("  # {n}")).unwrap_or_default());
                }
            }
            TokenCmd::Rm { name } => {
                if Vault::delete(&name)? { println!("deleted '{name}'"); } else { println!("no token '{name}'"); }
            }
        },
        Cmd::Key { cmd } => {
            let kn = cfg.agent.key_name.clone();
            match cmd {
                KeyCmd::Set => {
                    let value = read_secret("xAI API key (from https://console.x.ai, hidden): ")?;
                    if !value.starts_with("xai-") {
                        eprintln!("note: xAI keys usually start with 'xai-'");
                    }
                    Vault::set(&Token { name: kn.clone(), kind: TokenKind::Bearer, value, base_url: Some("https://api.x.ai".into()), header: None, note: Some("xAI API key".into()) })?;
                    println!("saved xAI key to Keychain as '{kn}'. Test it: omni-agent models");
                }
                KeyCmd::Status => match Vault::get(&kn)? {
                    Some(t) => println!("xAI key stored ({})", t.info().preview),
                    None => println!("no xAI key — run: omni-agent key set"),
                },
                KeyCmd::Rm => { Vault::delete(&kn)?; println!("removed"); }
            }
        }
        Cmd::Models => {
            let llm = make_llm(&cfg, None)?;
            for m in llm.models().await? { println!("{m}"); }
        }
        Cmd::Doctor => doctor(&cfg),
        Cmd::Config => println!("{}", Config::path().display()),
    }
    Ok(())
}

fn make_llm(cfg: &Config, model: Option<String>) -> Result<llm::Llm> {
    let key = match std::env::var("XAI_API_KEY") {
        Ok(k) if !k.is_empty() => k,
        _ => Vault::get(&cfg.agent.key_name)?
            .context("no xAI API key. Run: omni-agent key set   (get one at https://console.x.ai — API billing is separate from SuperGrok)")?
            .value,
    };
    llm::Llm::new(&cfg.agent.base_url, key, model.unwrap_or_else(|| cfg.agent.model.clone()))
}

fn read_secret(prompt: &str) -> Result<String> {
    let v = if std::io::stdin().is_terminal() {
        rpassword::prompt_password(prompt)?
    } else {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    };
    let v = v.trim().to_string();
    if v.is_empty() {
        bail!("empty value");
    }
    Ok(v)
}

fn doctor(cfg: &Config) {
    let ok = |b: bool| if b { "\x1b[32m✓\x1b[0m" } else { "\x1b[31m✗\x1b[0m" };
    println!("config      {} {}", ok(Config::path().exists()), Config::path().display());
    let key = Vault::get(&cfg.agent.key_name).ok().flatten().is_some() || std::env::var("XAI_API_KEY").is_ok();
    println!("xAI key     {} {}", ok(key), if key { "stored" } else { "missing → omni-agent key set" });
    let node = std::process::Command::new("node").arg("--version").output().ok().filter(|o| o.status.success());
    println!("node        {} {}", ok(node.is_some()), node.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|| "missing → brew install node".into()));
    let sc = browser::sidecar_dir();
    println!("sidecar     {} {}", ok(sc.as_ref().map(|d| d.join("node_modules/playwright").exists()).unwrap_or(false)),
        sc.map(|d| d.display().to_string()).unwrap_or_else(|| "missing → re-run install.sh".into()));
    match Vault::list() {
        Ok(l) => println!("tokens      {} {} stored", ok(true), l.len()),
        Err(e) => println!("tokens      {} keychain error: {e}", ok(false)),
    }
    println!("model       {}  ({})", cfg.agent.model, cfg.agent.base_url);
}
