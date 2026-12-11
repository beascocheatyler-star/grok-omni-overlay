// Playwright sidecar for omni-agent.
// Protocol: one JSON object per line on stdin {id, action, ...}; replies {id, ok, result|error} on stdout.
// Uses a persistent Chromium profile (OMNI_PROFILE_DIR) so you log in once and stay logged in.
// Docs: https://playwright.dev/docs/api/class-browsertype#browser-type-launch-persistent-context
import { chromium } from "playwright";
import readline from "node:readline";
import os from "node:os";
import path from "node:path";
import fs from "node:fs";

const profileDir = process.env.OMNI_PROFILE_DIR || path.join(os.homedir(), ".local/share/grok-omni/browser-profile");
const headed = process.env.OMNI_HEADED !== "0";
const MAX_TEXT = 12000;

let ctx = null;
let page = null;

async function ensure() {
  if (ctx) return;
  fs.mkdirSync(profileDir, { recursive: true });
  ctx = await chromium.launchPersistentContext(profileDir, {
    headless: !headed,
    viewport: { width: 1280, height: 860 },
    args: ["--disable-blink-features=AutomationControlled"],
  });
  page = ctx.pages()[0] || (await ctx.newPage());
  ctx.on("page", (p) => { page = p; });
}

// Tag visible interactive elements with data-omni-id and return a compact outline.
async function snapshot() {
  await ensure();
  await page.waitForLoadState("domcontentloaded").catch(() => {});
  const data = await page.evaluate((maxText) => {
    const sel = 'a[href], button, input, textarea, select, [role="button"], [role="link"], [role="tab"], [role="menuitem"], [role="checkbox"], [contenteditable="true"], summary, label';
    let n = 0;
    const items = [];
    for (const el of document.querySelectorAll(sel)) {
      const r = el.getBoundingClientRect();
      const st = getComputedStyle(el);
      if (r.width < 2 || r.height < 2 || st.visibility === "hidden" || st.display === "none") continue;
      const id = String(++n);
      el.setAttribute("data-omni-id", id);
      const label = (el.getAttribute("aria-label") || el.innerText || el.value || el.placeholder || el.title || el.name || "").trim().replace(/\s+/g, " ").slice(0, 80);
      const tag = el.tagName.toLowerCase();
      const type = el.getAttribute("type") || el.getAttribute("role") || "";
      const href = tag === "a" ? (el.getAttribute("href") || "").slice(0, 120) : "";
      items.push(`[${id}] <${tag}${type ? " " + type : ""}> ${label}${href ? "  → " + href : ""}`);
      if (items.length >= 250) break;
    }
    const text = (document.body?.innerText || "").replace(/\n{3,}/g, "\n\n").slice(0, maxText);
    return { items, text };
  }, MAX_TEXT);
  return { url: page.url(), title: await page.title(), elements: data.items.join("\n"), text: data.text };
}

function locator(target) {
  if (target == null || target === "") throw new Error("target required (element number from snapshot, CSS selector, or text=...)");
  const t = String(target);
  if (/^\d+$/.test(t)) return page.locator(`[data-omni-id="${t}"]`).first();
  return page.locator(t).first();
}

async function handle(req) {
  const a = req.action;
  if (a === "ping") return "pong";
  if (a === "close") { if (ctx) await ctx.close(); ctx = null; setTimeout(() => process.exit(0), 50); return "closed"; }
  await ensure();
  switch (a) {
    case "goto":
      await page.goto(req.url, { waitUntil: "domcontentloaded", timeout: 45000 });
      await page.waitForLoadState("networkidle", { timeout: 5000 }).catch(() => {});
      return snapshot();
    case "snapshot":
      return snapshot();
    case "click":
      await locator(req.target).click({ timeout: 15000 });
      await page.waitForLoadState("domcontentloaded").catch(() => {});
      await page.waitForTimeout(600);
      return snapshot();
    case "fill":
      await locator(req.target).fill(String(req.text ?? ""), { timeout: 15000 });
      return "filled";
    case "type":
      await locator(req.target).pressSequentially(String(req.text ?? ""), { delay: 20 });
      return "typed";
    case "select":
      await locator(req.target).selectOption(String(req.text ?? ""));
      return "selected";
    case "press":
      await page.keyboard.press(String(req.key || "Enter"));
      await page.waitForTimeout(600);
      return snapshot();
    case "scroll":
      await page.mouse.wheel(0, Number(req.text || 800));
      await page.waitForTimeout(400);
      return snapshot();
    case "back":
      await page.goBack().catch(() => {});
      return snapshot();
    case "wait":
      await page.waitForTimeout(Math.min(Number(req.text || 1000), 30000));
      return snapshot();
    case "eval": {
      const r = await page.evaluate(String(req.script || "null"));
      return JSON.stringify(r)?.slice(0, MAX_TEXT) ?? "undefined";
    }
    case "screenshot": {
      const out = req.path || path.join(os.homedir(), "OmniAgent", `shot-${Date.now()}.png`);
      fs.mkdirSync(path.dirname(out), { recursive: true });
      await page.screenshot({ path: out, fullPage: true });
      return `saved ${out}`;
    }
    case "set_cookies":
      // [{name, value, domain, path}] built by omni-agent from a Keychain cookie token
      await ctx.addCookies(req.cookies || []);
      return `set ${(req.cookies || []).length} cookies`;
    default:
      throw new Error(`unknown action ${a}`);
  }
}

const rl = readline.createInterface({ input: process.stdin });
rl.on("line", async (line) => {
  let req;
  try { req = JSON.parse(line); } catch { return; }
  try {
    const result = await handle(req);
    process.stdout.write(JSON.stringify({ id: req.id, ok: true, result }) + "\n");
  } catch (e) {
    process.stdout.write(JSON.stringify({ id: req.id, ok: false, error: String(e?.message || e).slice(0, 2000) }) + "\n");
  }
});
rl.on("close", async () => { if (ctx) await ctx.close().catch(() => {}); process.exit(0); });
