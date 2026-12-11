//! The OMNI operating loop: plan → act (tool calls) → observe → repeat → finish.

use crate::llm::Llm;
use crate::tools::{self, Ctx};
use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

pub const SYSTEM_PROMPT: &str = include_str!("../../../prompts/agent-system.md");

pub struct RunOpts {
    pub task: String,
    pub site: Option<String>,
    pub tokens: Vec<String>,
    pub confirm: bool,
    pub max_steps: u32,
    pub headed: bool,
    pub extra_instructions: String,
    pub verbose: bool,
}

pub async fn run(llm: &Llm, opts: RunOpts) -> Result<String> {
    let mut ctx = Ctx {
        http: reqwest::Client::builder()
            .user_agent(concat!("grok-omni-agent/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(120))
            .build()?,
        browser: None,
        headed: opts.headed,
        allowed_tokens: opts.tokens.clone(),
        secrets: vec![],
    };

    let mut system = SYSTEM_PROMPT.to_string();
    if !opts.extra_instructions.trim().is_empty() {
        system.push_str("\n\n## Extra instructions from the user\n");
        system.push_str(&opts.extra_instructions);
    }
    let mut user = format!("TASK: {}", opts.task);
    if let Some(s) = &opts.site {
        user.push_str(&format!("\nSITE: {s}"));
    }
    if !opts.tokens.is_empty() {
        user.push_str(&format!("\nTOKENS ENABLED FOR THIS RUN: {}", opts.tokens.join(", ")));
    }
    user.push_str(&format!("\nMODE: {}", if opts.confirm { "confirm (the user approves each action)" } else { "autonomous — do not ask questions, make reasonable choices and finish the task" }));

    let mut messages: Vec<Value> = vec![
        json!({"role": "system", "content": system}),
        json!({"role": "user", "content": user}),
    ];
    let defs = tools::definitions();
    let mut approve_all = !opts.confirm;
    let mut final_summary = String::from("(stopped: step limit reached)");

    'outer: for step in 1..=opts.max_steps {
        let msg = llm.chat(&messages, &defs).await?;
        messages.push(msg.clone());
        if let Some(c) = msg["content"].as_str().filter(|c| !c.trim().is_empty()) {
            eprintln!("\x1b[36m● grok\x1b[0m {}", c.trim());
        }
        let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        if calls.is_empty() {
            final_summary = msg["content"].as_str().unwrap_or("").to_string();
            break;
        }
        for call in calls {
            let id = call["id"].as_str().unwrap_or("").to_string();
            let name = call["function"]["name"].as_str().unwrap_or("").to_string();
            let args: Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or(json!({}));

            if name == "finish" {
                final_summary = args["summary"].as_str().unwrap_or("done").to_string();
                messages.push(json!({"role": "tool", "tool_call_id": id, "content": "ok"}));
                break 'outer;
            }
            eprintln!("\x1b[33m▶ [{step}] {name}\x1b[0m {}", short(&args));

            if !approve_all && !tools::is_read_only(&name, &args) {
                match ask("   allow? [y]es / [n]o / [a]ll / [q]uit: ") {
                    'a' => approve_all = true,
                    'y' => {}
                    'q' => { final_summary = "(stopped by user)".into(); break 'outer; }
                    _ => {
                        messages.push(json!({"role": "tool", "tool_call_id": id, "content": "The user declined this action. Choose a different approach or finish."}));
                        continue;
                    }
                }
            }

            let result = match tools::execute(&mut ctx, &name, &args).await {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e:#}"),
            };
            if opts.verbose {
                eprintln!("{}", truncate(&result, 1500));
            } else {
                eprintln!("   {}", truncate(result.lines().next().unwrap_or(""), 160));
            }
            messages.push(json!({"role": "tool", "tool_call_id": id, "content": result}));
        }
    }

    if let Some(b) = ctx.browser.take() {
        b.close().await;
    }
    Ok(final_summary)
}

fn ask(prompt: &str) -> char {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    // read from the terminal even if stdin is a pipe
    let line = std::fs::File::open("/dev/tty")
        .ok()
        .and_then(|f| std::io::BufReader::new(f).lines().next())
        .and_then(|l| l.ok())
        .unwrap_or_default();
    line.trim().chars().next().unwrap_or('n').to_ascii_lowercase()
}

fn short(v: &Value) -> String {
    truncate(&v.to_string(), 200)
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
