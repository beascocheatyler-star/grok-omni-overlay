#!/usr/bin/env bash
# Grok Omni — one-line installer for macOS (Apple Silicon or Intel).
#
#   curl -fsSL https://raw.githubusercontent.com/beascocheatyler-star/grok-omni-overlay/main/install.sh | bash
#
# Safe to re-run: every step checks first and only does what's missing, and a
# re-run updates to the latest commit and rebuilds.
#
# Env overrides: OMNI_REPO, OMNI_BRANCH, OMNI_SRC (checkout dir), OMNI_BIN_DIR,
#                OMNI_SKIP_APP=1, OMNI_SKIP_AGENT=1, OMNI_NO_LAUNCH=1
set -euo pipefail

REPO_URL="${OMNI_REPO:-https://github.com/beascocheatyler-star/grok-omni-overlay.git}"
BRANCH="${OMNI_BRANCH:-main}"
BIN_DIR="${OMNI_BIN_DIR:-$HOME/.local/bin}"
SHARE_DIR="$HOME/.local/share/grok-omni"
APP_NAME="Grok Omni.app"
DEST_DIR="/Applications"

bold=$'\033[1m'; dim=$'\033[2m'; green=$'\033[32m'; yellow=$'\033[33m'; red=$'\033[31m'; reset=$'\033[0m'
step() { printf '\n%s==>%s %s%s%s\n' "$green" "$reset" "$bold" "$*" "$reset"; }
info() { printf '    %s\n' "$*"; }
die()  { printf '%sxx%s  %s\n' "$red" "$reset" "$*" >&2; exit 1; }
warn() { printf '%s!!%s  %s\n' "$yellow" "$reset" "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

# If run from inside a checkout (./install.sh), build that checkout instead of cloning.
SCRIPT_DIR=""
if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi
if [[ -n "${OMNI_SRC:-}" ]]; then
  SRC="$OMNI_SRC"; MANAGED_CHECKOUT=0
elif [[ -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/app/src-tauri/tauri.conf.json" ]]; then
  SRC="$SCRIPT_DIR"; MANAGED_CHECKOUT=0
else
  SRC="$HOME/.grok-omni/src"; MANAGED_CHECKOUT=1
fi

# ── 0. macOS only ────────────────────────────────────────────────────────────
[[ "$(uname -s)" == "Darwin" ]] || die "This installer is for macOS. (The Rust code builds on Linux too; see README.)"
info "${dim}macOS $(sw_vers -productVersion) · $(uname -m) · source: $SRC${reset}"

# ── 1. Xcode Command Line Tools ─────────────────────────────────────────────
step "Xcode Command Line Tools"
if xcode-select -p >/dev/null 2>&1; then
  info "already installed ($(xcode-select -p))"
else
  xcode-select --install >/dev/null 2>&1 || true
  die "A dialog just opened to install the Command Line Tools. Click Install, wait for it to finish, then run this same command again."
fi

# ── 2. Homebrew ──────────────────────────────────────────────────────────────
step "Homebrew"
load_brew() {
  local b
  for b in /opt/homebrew/bin/brew /usr/local/bin/brew; do
    if [[ -x "$b" ]]; then eval "$("$b" shellenv)"; return 0; fi
  done
  return 1
}
if have brew || load_brew; then
  info "already installed ($(brew --prefix))"
else
  info "installing Homebrew (you may be asked for your Mac password)…"
  NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)" </dev/tty
  load_brew || die "Homebrew install failed"
fi
BREW_LINE="eval \"\$($(brew --prefix)/bin/brew shellenv)\""
if ! grep -qsF "$BREW_LINE" "$HOME/.zprofile"; then
  printf '\n%s\n' "$BREW_LINE" >> "$HOME/.zprofile"
  info "added Homebrew to ~/.zprofile"
fi

# ── 3. Rust (rustup) ─────────────────────────────────────────────────────────
step "Rust toolchain"
# shellcheck disable=SC1091
if [[ -f "$HOME/.cargo/env" ]]; then source "$HOME/.cargo/env"; fi
if have rustup; then
  info "rustup present; making sure stable is installed"
  rustup toolchain install stable --profile minimal >/dev/null 2>&1 || warn "rustup update failed; continuing with the current toolchain"
else
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi
info "$(rustc --version)"

# ── 4. Node.js (Tauri CLI + Playwright) ──────────────────────────────────────
step "Node.js"
node_major() { node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0; }
if have node && (( $(node_major) >= 18 )); then
  info "node $(node --version)"
else
  brew install node
  info "node $(node --version)"
fi
have git || brew install git

# ── 5. Get / update the source ───────────────────────────────────────────────
step "Source code"
if [[ "$MANAGED_CHECKOUT" == 1 ]]; then
  if [[ -d "$SRC/.git" ]]; then
    git -C "$SRC" fetch --depth 1 origin "$BRANCH"
    git -C "$SRC" checkout -q -B "$BRANCH" FETCH_HEAD
    info "updated $SRC to $(git -C "$SRC" rev-parse --short HEAD)"
  else
    mkdir -p "$(dirname "$SRC")"
    git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$SRC"
  fi
else
  info "using local checkout $SRC"
fi
cd "$SRC"

# ── 6. Build + install the menu-bar app (Tauri) ─────────────────────────────
if [[ "${OMNI_SKIP_APP:-0}" != 1 ]]; then
  step "Building Grok Omni.app (first build takes ~3-6 min)"
  (
    cd app
    npm ci --no-audit --no-fund 2>/dev/null || npm install --no-audit --no-fund
    npx --no-install tauri build --bundles app
  )
  BUILT="$SRC/target/release/bundle/macos/$APP_NAME"
  [[ -d "$BUILT" ]] || die "build finished but $BUILT is missing"

  [[ -w "$DEST_DIR" ]] || DEST_DIR="$HOME/Applications"
  mkdir -p "$DEST_DIR"
  osascript -e 'tell application "Grok Omni" to quit' >/dev/null 2>&1 || true
  pkill -x grok-omni >/dev/null 2>&1 || true
  sleep 1
  rm -rf "${DEST_DIR:?}/$APP_NAME"
  ditto "$BUILT" "$DEST_DIR/$APP_NAME"
  xattr -dr com.apple.quarantine "$DEST_DIR/$APP_NAME" 2>/dev/null || true
  info "installed $DEST_DIR/$APP_NAME"
fi

# ── 7. Build + install omni-agent CLI + Playwright sidecar ──────────────────
if [[ "${OMNI_SKIP_AGENT:-0}" != 1 ]]; then
  step "Installing omni-agent → $BIN_DIR"
  cargo install --path crates/omni-agent --root "$(dirname "$BIN_DIR")" --locked --force --quiet
  info "$("$BIN_DIR/omni-agent" --version)"

  if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    PATH_LINE="export PATH=\"$BIN_DIR:\$PATH\""
    if ! grep -qsF "$PATH_LINE" "$HOME/.zshrc"; then
      printf '\n%s\n' "$PATH_LINE" >> "$HOME/.zshrc"
      info "added $BIN_DIR to PATH in ~/.zshrc"
    fi
    export PATH="$BIN_DIR:$PATH"
  fi

  step "Playwright browser sidecar"
  mkdir -p "$SHARE_DIR/sidecar"
  cp sidecar/agent-browser.mjs sidecar/package.json "$SHARE_DIR/sidecar/"
  if [[ -f sidecar/package-lock.json ]]; then cp sidecar/package-lock.json "$SHARE_DIR/sidecar/"; fi
  (
    cd "$SHARE_DIR/sidecar"
    npm ci --no-audit --no-fund --omit=dev 2>/dev/null || npm install --no-audit --no-fund --omit=dev
    npx --no-install playwright install chromium
  )
  info "sidecar ready at $SHARE_DIR/sidecar"

  "$BIN_DIR/omni-agent" config >/dev/null   # writes ~/.config/grok-omni/config.toml if missing
fi

# ── 8. Launch ────────────────────────────────────────────────────────────────
if [[ "${OMNI_SKIP_APP:-0}" != 1 && "${OMNI_NO_LAUNCH:-0}" != 1 ]]; then
  open "$DEST_DIR/$APP_NAME" || true
fi

KEY_STATUS="$("$BIN_DIR/omni-agent" key status 2>/dev/null || true)"

cat <<EOF

${green}${bold}✓ Grok Omni is installed.${reset}

${bold}1. Open Grok anywhere:${reset} press ${bold}⌘G${reset} (or ${bold}⌃G${reset}). Sign in to grok.com once in the window;
   your SuperGrok login is remembered. Menu-bar icon → settings, browser mode, tokens.

${bold}2. If ⌘G does nothing:${reset}
   • System Settings → Privacy & Security → ${bold}Accessibility${reset} → + → add "Grok Omni" → toggle on.
   • Another app may own ⌘G; change "hotkeys" in ~/.config/grok-omni/config.toml, then menu → Reload Config.
   • Browser mode (menu → Hotkey → Browser Tab) asks once for ${bold}Automation${reset} permission to control Chrome/Safari.

${bold}3. Add your xAI API key for the agent${reset} (${KEY_STATUS:-not set}):
     omni-agent key set          ${dim}# paste the key from https://console.x.ai (hidden input)${reset}
     omni-agent models           ${dim}# test it${reset}
   ${dim}SuperGrok (\$30/mo, grok.com) and the xAI API are billed separately.${reset}

${bold}4. Give it tokens + tasks:${reset}
     omni-agent token add github --kind bearer --base-url https://api.github.com
     omni-agent "list my open GitHub PRs and summarize review comments" --token github
     omni-agent doctor

${dim}Open a new terminal (or run: source ~/.zshrc) so 'omni-agent' is on your PATH.${reset}
EOF
