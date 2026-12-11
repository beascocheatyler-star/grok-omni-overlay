#!/usr/bin/env bash
# Removes Grok Omni. Keeps your Keychain tokens and config unless you pass --purge.
set -euo pipefail
osascript -e 'tell application "Grok Omni" to quit' >/dev/null 2>&1 || true
rm -rf "/Applications/Grok Omni.app" "$HOME/Applications/Grok Omni.app"
rm -f "$HOME/.local/bin/omni-agent"
rm -rf "$HOME/.local/share/grok-omni/sidecar" "$HOME/.grok-omni"
rm -f "$HOME/Library/LaunchAgents/Grok Omni.plist"
if [[ "${1:-}" == "--purge" ]]; then
  rm -rf "$HOME/.config/grok-omni" "$HOME/.local/share/grok-omni"
  # delete every Keychain item for this app
  while security delete-generic-password -s dev.beascochea.grok-omni >/dev/null 2>&1; do :; done
  echo "Purged config, browser profile and Keychain tokens."
fi
echo "Grok Omni removed."
