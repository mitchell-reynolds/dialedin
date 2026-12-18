// What the end-to-end scripts share: dialedin-devserver on a port with data of
// its own, Chrome on its page, and the words the checks are written in.

import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const OUT = "e2e/out";
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function assert(cond, message) {
  if (!cond) throw new Error(`assertion failed: ${message}`);
  console.log(`  ok  ${message}`);
}

/** Assert something that comes true soon: changes reach the engine a moment later. */
export async function eventually(fn, message, timeoutMs = 5_000) {
  const t0 = Date.now();
  while (!(await fn())) {
    if (Date.now() - t0 > timeoutMs) throw new Error(`assertion failed: ${message}`);
    await sleep(100);
  }
  console.log(`  ok  ${message}`);
}

/**
 * Run `checks` against a server and a browser of their own, then exit: with 0
 * if every check passed. A failure leaves e2e/out/failure-<name>.png.
 */
export async function run(name, port, checks) {
  mkdirSync(OUT, { recursive: true });
  const base = `http://127.0.0.1:${port}`;
  const dataDir = join(tmpdir(), `dialedin-${name}-${Date.now()}`);
  // As a Mac: the window then shows Uninstall, which only the Mac app can carry out.
  const server = spawn("target/debug/dialedin-devserver", ["--port", String(port), "--static", "dist", "--data-dir", dataDir, "--platform", "macos"], {
    stdio: ["ignore", "inherit", "inherit"],
  });

  async function rpc(method, params = {}) {
    const res = await fetch(`${base}/rpc`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ method, params }),
    });
    const body = await res.json();
    if (!body.ok) throw new Error(`${method}: ${body.error.message}`);
    return body.result;
  }

  /** Wait for the engine's snapshot to be as `fn` wants it, and return it. */
  async function until(what, fn, timeoutMs = 120_000) {
    const t0 = Date.now();
    for (;;) {
      const snap = await rpc("app.snapshot");
      if (snap && fn(snap)) return snap;
      if (Date.now() - t0 > timeoutMs) throw new Error(`timed out waiting for: ${what}`);
      await sleep(100);
    }
  }

  let browser;
  let failed = false;
  try {
    for (let i = 0; i < 50; i++) {
      try {
        await rpc("app.status");
        break;
      } catch {
        await sleep(100);
      }
    }
    // CHROME_PATH runs that browser; otherwise the Chrome that is installed.
    browser = await chromium.launchPersistentContext("", {
      executablePath: process.env.CHROME_PATH || undefined,
      channel: process.env.CHROME_PATH ? undefined : "chrome",
      args: ["--no-sandbox"],
      viewport: { width: 1180, height: 760 },
      deviceScaleFactor: Number(process.env.DIALEDIN_E2E_SCALE ?? 1),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
    page.on("pageerror", (e) => errors.push(String(e)));
    const shot = (file) => page.screenshot({ path: `${OUT}/${file}.png` });

    await checks({ page, base, rpc, until, shot });
    assert(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
    console.log(`\nAll checks passed. Screenshots are in ${OUT}.`);
  } catch (e) {
    failed = true;
    console.error(`\nFAILED: ${e.message}`);
    try {
      const pages = browser?.pages() ?? [];
      if (pages.length) await pages[pages.length - 1].screenshot({ path: `${OUT}/failure-${name}.png` });
    } catch {}
  } finally {
    await browser?.close();
    server.kill();
    rmSync(dataDir, { recursive: true, force: true });
    process.exit(failed ? 1 : 0);
  }
}
