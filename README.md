# Grok Omni

**Press ⌘G anywhere on your Mac → Grok appears.** Your own grok.com (SuperGrok) in a floating, always-on-top window, or in your browser. Plus **`omni-agent`**: hand it a task and the name of a token, and Grok (via the xAI API) does the work on your sites through their APIs or a real browser, without stopping to ask questions.

Built from scratch in **Rust**: Tauri v2 menu-bar app + a Rust CLI agent + a small Playwright sidecar. One command installs everything.

```bash
curl -fsSL https://raw.githubusercontent.com/beascocheatyler-star/grok-omni-overlay/main/install.sh | bash
```

---

## What you get

| Piece | What it does |
|---|---|
| **Grok Omni.app** (menu bar) | ⌘G / ⌃G toggles a frameless-style, resizable, always-on-top window that loads **https://grok.com**. That's the real Grok with your SuperGrok login: every model, voice, image, Imagine, projects, history, the same as the app. Remembers size and position, lives in the menu bar, remembers your login, can launch at login. |
| **Browser mode** | Flip one setting (menu → *Hotkey → Browser Tab*, or `mode = "browser"`) and ⌘G focuses your existing grok.com tab in Chrome / Safari / Brave / Edge, or opens one. |
| **Token vault** | Named tokens (API keys, bearer tokens, cookies, custom headers) stored **only in macOS Keychain**. Add them from the menu (*Tokens…*) or the CLI. Each token can be locked to one host. |
| **`omni-agent`** | `omni-agent "do X" --token mysite`. Grok plans the task, calls APIs with your token (it never sees the secret), drives a persistent Chromium profile when there is no API, saves outputs to `~/OmniAgent/`, and reports back. **Autonomous by default**; add `--confirm` to approve each action. |

> **Billing note:** your **SuperGrok** subscription (~$30/mo) powers the grok.com window. **`omni-agent` uses the xAI API**, which is billed separately (pay-as-you-go credits at [console.x.ai](https://console.x.ai)). See [xAI models & pricing](https://docs.x.ai/developers/models).

---

## Install (macOS 11+, Apple Silicon or Intel)

```bash
curl -fsSL https://raw.githubusercontent.com/beascocheatyler-star/grok-omni-overlay/main/install.sh | bash
```

The installer can be re-run safely. It checks each step and does only what's missing:

1. Xcode Command Line Tools (opens Apple's dialog if missing, then asks you to re-run)
2. Homebrew (if missing)
3. Rust via rustup
4. Node.js ≥ 18 (for the Tauri CLI + Playwright)
5. Clones / updates this repo into `~/.grok-omni/src`
6. `tauri build` → copies **Grok Omni.app** to `/Applications`
7. `cargo install` → **omni-agent** in `~/.local/bin` (added to your PATH in `~/.zshrc`)
8. Playwright sidecar + Chromium in `~/.local/share/grok-omni/sidecar`
9. Writes `~/.config/grok-omni/config.toml` and launches the app

Then:

```bash
omni-agent key set     # paste your xAI API key (hidden input) → stored in Keychain
omni-agent doctor      # everything green?
```

**Permissions (one time):**
- **Accessibility.** The global shortcut normally works without it. If ⌘G does nothing, go to System Settings → Privacy & Security → Accessibility → **+** → *Grok Omni* → on.
- **Automation.** In browser mode, macOS asks once to let Grok Omni control Chrome/Safari. That permission is what lets it focus your existing tab.
- **Microphone.** Grok voice mode asks the first time you use it.

From a local clone instead: `git clone https://github.com/beascocheatyler-star/grok-omni-overlay && cd grok-omni-overlay && ./install.sh`.
Uninstall: `./uninstall.sh` (add `--purge` to also delete Keychain tokens, config and browser profile).

---

## Use it

### The overlay
- **⌘G** (or **⌃G**) shows the window, and pressing it again hides it and puts you back in the app you were using. The close button only hides the window. To exit, use menu bar → Quit.
- Sign in to grok.com once. The WKWebView cookie store persists, so you stay signed in. If Google sign-in refuses the embedded view, use *Sign in with X* or email.
- Links to other sites open in your normal browser. grok.com and its sign-in providers stay in the overlay.
- Menu bar icon: toggle, open in browser, **window vs browser mode**, always-on-top, launch at login, Tokens…, reload grok.com, edit / reload config.

### Config: `~/.config/grok-omni/config.toml`
```toml
mode = "window"              # or "browser"
hotkeys = ["Cmd+G", "Ctrl+G"] # any combo: "Cmd+Shift+G", "Alt+Space", ...
url = "https://grok.com"
browser = "default"          # "Google Chrome", "Safari", "Arc", "Brave Browser", "Microsoft Edge"
always_on_top = true
hide_on_blur = false         # Spotlight-style auto-hide
hide_dock_icon = true
autostart = false
window_style = "minimal"     # or "frameless"

[agent]
model = "grok-4.7"
max_steps = 40
confirm = false              # autonomous by default
headed = true                # watch the automation browser work
```
> ⌘G is also "Find Next" in many apps. While Grok Omni runs, the global hotkey takes it. If you want to keep Find Next, set `hotkeys = ["Ctrl+G"]`.

### Tokens
```bash
omni-agent token add github  --kind bearer --base-url https://api.github.com
omni-agent token add myapi   --kind header --header X-Api-Key --base-url https://api.example.com
omni-agent token add mysite  --kind cookie --base-url https://example.com     # paste "a=1; b=2"
omni-agent token list        # names + previews only
omni-agent token rm myapi
```
Or use the menu: **Tokens…** opens a small local window that writes straight to Keychain.

| kind | sent as |
|---|---|
| `bearer` | `Authorization: Bearer <token>` |
| `header` | `<header>: <token>` |
| `cookie` | `Cookie: <token>` for HTTP, and can be loaded into the agent browser |
| `query` | `?<header>=<token>` |
| `basic` | `Authorization: Basic base64(user:pass)` |

### The agent
```bash
omni-agent "list my open GitHub PRs, summarize every unresolved review comment, save as prs.md" --token github
omni-agent "go to news.ycombinator.com and save the top 30 AI-related posts with links to hn.md"
omni-agent "check https://status.example.com every page and tell me what's degraded" --headless
omni-agent "clean up my GitHub notifications older than 30 days" --token github --confirm
omni-agent models     # which models your key can use
```
Flags: `--token NAME` (repeatable; limits which tokens it may use), `--site URL`, `--confirm`, `--yolo` (default), `--model`, `--max-steps`, `--headless`, `-v`.

The browser profile (`~/.local/share/grok-omni/browser-profile`) is persistent. The first time a site needs a login, run a task with the default headed browser, log in in that window, and it stays logged in for later runs.

Both modes run at the same time: the overlay is one process and each `omni-agent` run is another, so ⌘G works while the agent is busy.

---

## Architecture

```mermaid
flowchart LR
  subgraph Mac
    HK["⌘G / ⌃G<br/>global shortcut"] --> APP
    subgraph APP["Grok Omni.app (Tauri v2, Rust)"]
      TRAY[Menu-bar tray] --- WIN["Overlay window<br/>WKWebView → grok.com<br/>(no IPC access)"]
      TRAY --- TOK["Tokens window<br/>(local UI, IPC)"]
    end
    APP -- "mode=browser<br/>osascript/open" --> BR[Chrome / Safari tab<br/>grok.com]
    KC[(macOS Keychain<br/>service dev.beascochea.grok-omni)]
    TOK -- keyring crate --> KC
    CLI["omni-agent (Rust CLI)"] -- keyring --> KC
    CLI -- "JSON lines / stdio" --> PW["Playwright sidecar (Node)<br/>persistent Chromium profile"]
    CFG[[~/.config/grok-omni/config.toml]] -.-> APP & CLI
  end
  WIN -- "your SuperGrok session" --> GROK[(grok.com)]
  CLI -- "chat/completions + tools<br/>Bearer xai key" --> XAI[(api.x.ai/v1)]
  CLI -- "token attached only for its base_url" --> API[(Your sites' APIs)]
  PW --> WEB[(Any website)]
```

**Agent loop** (`crates/omni-agent/src/agent.rs`): system prompt ([prompts/agent-system.md](prompts/agent-system.md)) → Grok picks tools → Rust executes → results go back to Grok → repeat until `finish` or `max_steps`. Tools: `list_tokens`, `http_request`, `browser` (goto / snapshot / click / fill / type / select / press / scroll / back / wait / eval / screenshot), `browser_use_cookie`, `read_file`, `save_file`, `finish`.

```
grok-omni-overlay/
├── install.sh / uninstall.sh      one-line installer (idempotent)
├── Cargo.toml                     workspace
├── crates/omni-core/              config + Keychain vault (shared)
├── crates/omni-agent/             CLI agent: llm.rs, agent.rs, tools.rs, browser.rs
├── app/src-tauri/                 Tauri v2 menu-bar app (main.rs, tauri.conf.json, capabilities/)
├── app/ui/                        local Tokens window (plain HTML, no framework)
├── sidecar/agent-browser.mjs      Playwright driver
└── prompts/                       agent + overlay system prompts
```

### Why this stack
- **Tauri v2 over Electron.** It uses the system WKWebView instead of shipping Chromium, so the app is a few MB, uses little RAM, and has a Rust core. Official plugins cover exactly what this app needs: [global-shortcut](https://v2.tauri.app/plugin/global-shortcut/), [window-state](https://v2.tauri.app/plugin/window-state/), [autostart](https://v2.tauri.app/plugin/autostart/), [single-instance](https://v2.tauri.app/plugin/single-instance/), and [tray](https://v2.tauri.app/learn/system-tray/).
- **grok.com in a webview instead of a custom chat UI.** You get 100% of SuperGrok's features with no API cost, and it stays current when xAI ships something new.
- **Rust CLI agent.** One static binary with async `reqwest`/`tokio` and the same vault crate as the app.
- **xAI API, OpenAI-compatible.** `POST /v1/chat/completions` with `tools`. See the [xAI API reference](https://docs.x.ai/docs/api-reference) and [function calling](https://docs.x.ai/docs/guides/function-calling).
- **Playwright persistent context.** A real browser, logins that persist, and reliable selectors. See [launchPersistentContext](https://playwright.dev/docs/api/class-browsertype#browser-type-launch-persistent-context).
- **`keyring` crate → macOS Keychain.** It uses the OS-encrypted store through Security.framework. See [keyring docs](https://docs.rs/keyring).

---

## Security & privacy
- **Secrets live only in Keychain.** Every token is a generic-password item under service `dev.beascochea.grok-omni`. The list of token names is also stored there. Nothing is written to disk in plaintext, and you can inspect or delete items in *Keychain Access.app*.
- **The model never sees token values.** Grok refers to a token by name and the Rust side attaches it. Any echo of a secret in a response is replaced with `<redacted>` before it goes back to the model.
- **Host scoping.** A token with `--base-url` is only ever sent to that exact scheme + host + port. Anything else is refused. Tokens without a base URL are only sent over https.
- **The overlay is isolated.** grok.com is a remote origin with no Tauri capability ([capabilities/default.json](app/src-tauri/capabilities/default.json)), so it cannot call the vault commands. Only the bundled local Tokens window can. See Tauri's [capabilities](https://v2.tauri.app/security/capabilities/) docs.
- **Explicit data flow.** grok.com only sees what you type into it. `omni-agent` sends page text and API responses to the xAI API only while you're running a task.
- **Autonomous ≠ reckless.** The default system prompt still tells the agent to take irreversible steps (payments, deletes, messaging other people) only when the task clearly asks for them. `--confirm` gates every non-read-only action.
- **Out of scope.** No LMS/Canvas integration, and the agent prompt declines to complete or submit graded coursework or exams for someone.
- Logins in the agent's browser profile live in `~/.local/share/grok-omni/browser-profile`. Delete that folder to sign out everywhere.

---

## Develop
```bash
cargo test --workspace
cd app && npm install && npx tauri dev          # run the app with hot reload
cargo run -p omni-agent -- doctor
OMNI_SIDECAR_DIR=$PWD/sidecar cargo run -p omni-agent -- "open example.com and describe it"
```
CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) builds the `.app` and the agent on a macOS runner on every push.

## Roadmap
- [ ] Hotkey **"Ask about this"**: copy the selected text or a screenshot of the front window straight into the overlay prompt
- [ ] Chrome MV3 side-panel extension: inject grok.com next to any page, with one-click "send page to Grok"
- [ ] `omni-agent` from the menu bar: a task box, live log, and stop button
- [ ] Streaming responses + `--resume` sessions for long agent runs
- [ ] Per-token allowlists of HTTP methods, plus spend caps on xAI tokens per run
- [ ] Optional encrypted export/import of the vault
- [ ] Signed + notarized release builds and a Homebrew cask (`brew install --cask grok-omni`)
- [ ] Linux build (the code already compiles; needs a tray-icon test pass)

## Sample system prompts
See [prompts/overlay-system-prompts.md](prompts/overlay-system-prompts.md) for prompts to paste into grok.com → Customize and into the agent's `extra_instructions`. The agent's own prompt is in [prompts/agent-system.md](prompts/agent-system.md).

## Sources
- Tauri v2: [global shortcut](https://v2.tauri.app/plugin/global-shortcut/) · [window state](https://v2.tauri.app/plugin/window-state/) · [autostart](https://v2.tauri.app/plugin/autostart/) · [system tray](https://v2.tauri.app/learn/system-tray/) · [capabilities](https://v2.tauri.app/security/capabilities/) · [macOS bundle](https://v2.tauri.app/distribute/macos-application-bundle/)
- xAI: [API reference](https://docs.x.ai/docs/api-reference) · [function calling](https://docs.x.ai/docs/guides/function-calling) · [models & pricing](https://docs.x.ai/developers/models) · [console](https://console.x.ai)
- [Playwright persistent context](https://playwright.dev/docs/api/class-browsertype#browser-type-launch-persistent-context) · [keyring crate](https://docs.rs/keyring) · [rustup](https://rustup.rs) · [Homebrew](https://brew.sh)

MIT © Tyler Beascochea
