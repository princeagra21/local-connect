import { chromium } from "playwright";
import { preview } from "vite";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import assert from "node:assert/strict";
import { captureScreens } from "./screenshots.mjs";
const docs = process.argv.includes("--screenshots");
const dir = "../../evidence/ui-0.1.8/";
mkdirSync(dir, { recursive: true });
const server = await preview({
  preview: { host: "127.0.0.1", port: 4218, strictPort: true },
});
const cached = join(
  process.env.USERPROFILE || ".",
  "AppData/Local/ms-playwright/chromium_headless_shell-1255/chrome-headless-shell-win64/chrome-headless-shell.exe",
);
let browser;
try {
  browser = await chromium.launch({
    executablePath:
      process.env.CHROME_EXE || (existsSync(cached) ? cached : undefined),
  });
  const errors = [];
  for (const [width, scale, mode] of docs
    ? [
        [414, 2, "light"],
        [414, 2, "dark"],
      ]
    : [
        [460, 1, "light"],
        [340, 1.25, "light"],
        [460, 1.5, "dark"],
        [340, 2, "dark"],
        [340, 1, "contrast"],
      ]) {
    const page = await browser.newPage({
      viewport: { width, height: docs ? 554 : 640 },
      deviceScaleFactor: scale,
      colorScheme: mode === "dark" ? "dark" : "light",
      forcedColors: mode === "contrast" ? "active" : "none",
      reducedMotion: "reduce",
    });
    page.setDefaultTimeout(3500);
    page.on("pageerror", (e) => errors.push(e.message));
    // This adapter exists only in Playwright. It is never shipped.
    await page.addInitScript(() => {
      const calls = [],
        handlers = {},
        callbacks = [];
      const state = {
        id: "7K3M9P2DR6TW",
        revision: 1,
        name: "Office PC",
        devices: [],
        nearby: [],
        network_devices: [],
        automatic_discovery: true,
        remembered_lans: 0,
        portable: true,
        access: [],
        paused: false,
        lan: true,
        adapters: [
          {
            ip: "172.22.48.1",
            index: 5,
            prefix: 20,
            kind: "Hyper-V",
            alias: "vEthernet (Default Switch)",
            automatic: true,
            profile: "Local",
            enabled: true,
            listening: true,
          },
          {
            ip: "192.168.1.8",
            index: 8,
            prefix: 24,
            kind: "Ethernet",
            alias: "Ethernet",
            automatic: false,
            profile: "Public",
            rememberable: true,
            network: "sample",
            enabled: false,
            listening: false,
          },
        ],
        startup: false,
        pair: null,
        notice: null,
      };
      window.test = {
        state,
        calls,
        update(patch) {
          Object.assign(state, patch);
          state.revision++;
          handlers.changed({ payload: state.revision });
        },
      };
      window.__TAURI_INTERNALS__ = {
        transformCallback(fn) {
          callbacks.push(fn);
          return callbacks.length - 1;
        },
        async invoke(command, args) {
          if (command === "plugin:event|listen") {
            handlers[args.event] = callbacks[args.handler];
            return args.handler;
          }
          if (command !== "intent") throw Error(command);
          const op = args.op;
          if (op.type === "snapshot") return structuredClone(state);
          calls.push(op);
          if (op.type === "firewall_hint")
            return {
              status: window.test.rule ?? "missing",
              port: 47181,
              lookup: true,
              path: "C:\\Test\\Portable\\Local-Connect-Portable.exe",
            };
          if (op.type === "find_pcs") {
            if (op.ip !== "192.168.1.8" || op.network !== "sample")
              throw "Unexpected interface";
            if (op.direct)
              return op.direct === "192.168.1.62"
                ? [
                    {
                      id: "7K3M9P2DR6TY",
                      ip: op.direct,
                      name: "Wi-Fi laptop",
                      via: "Ethernet",
                      local_ip: op.ip,
                    },
                  ]
                : [];
            if (window.test.noReply) return [];
            return op.id === "123456789012"
              ? []
              : [{ id: "7K3M9P2DR6TX", ip: "192.168.1.42" }];
          }
          if (op.type === "rename")
            state.devices.find((d) => d.grant === op.grant).name =
              op.name.trim();
          if (op.type === "remove")
            state.devices = state.devices.filter((d) => d.grant !== op.grant);
          if (op.type === "decide") state.pair = null;
          if (op.type === "network") {
            const a = state.adapters.find((a) => a.index === op.index);
            a.enabled = a.listening = op.value;
            state.remembered_lans = op.value ? 1 : 0;
          }
          if (op.type === "automatic_discovery")
            state.automatic_discovery = op.value;
          if (op.type === "forget_lans") {
            state.remembered_lans = 0;
            state.adapters[1].listening = state.adapters[1].enabled = false;
          }
          if (op.type === "pause") state.paused = op.value;
          if (op.type === "invite")
            return { size: 1, modules: [false], seconds: 300 };
          if (op.type === "begin")
            throw "Enter the 12 characters shown in My ID.";
          state.revision++;
        },
      };
    });
    const fits = async () => {
      const ok = await page.evaluate(() =>
        [
          document.documentElement,
          ...document.querySelectorAll(
            "main, header, dialog, footer, .row, .scroll, .actions, .buttons",
          ),
        ].every((el) => el.scrollWidth <= el.clientWidth + 1),
      );
      assert(ok, "Horizontal overflow at " + width + " scale " + scale);
    };
    const btn = (name) => page.getByRole("button", { name, exact: true });
    await page.goto("http://127.0.0.1:4218");
    await page.getByText("Looking for nearby PCs").waitFor();
    await fits();
    if (docs) {
      await captureScreens(page, mode, fits);
      await page.close();
      continue;
    }
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "empty.png" });
    await page.evaluate(() => {
      const device = (name, ip, via = "Ethernet") => ({
        ip,
        name,
        via,
        local_ip: via === "Hyper-V" ? "172.22.48.1" : "192.168.1.8",
        reachable: via !== "Hyper-V",
        permanent: via === "Hyper-V",
      });
      window.test.update({
        network_devices: [
          device("DESKTOP-ACCOUNTS", "192.168.1.65"),
          device("LAPTOP-TEAM", "192.168.1.69"),
          device("OnePlus-Phone", "192.168.1.40"),
          device(null, "172.22.55.101", "Hyper-V"),
          device(null, "172.22.55.102", "Hyper-V"),
        ],
      });
    });
    await page.getByText("LAPTOP-TEAM").waitFor();
    assert.equal(
      await page.getByRole("button", { name: /^Pair with/ }).count(),
      0,
    );
    assert.equal(
      await page.getByText("Virtual machine", { exact: true }).count(),
      2,
    );
    assert.equal(await page.getByText("OnePlus-Phone").isVisible(), false);
    assert.deepEqual(await page.evaluate(() => window.test.calls), []);
    await fits();
    if (width === 460 || scale === 2)
      await page.screenshot({
        path: dir + "network-" + width + "-" + mode + ".png",
      });
    await btn("Check Local Connect on 192.168.1.69").click();
    await page.getByText(/No reply\. Open Local Connect/).waitFor();
    assert.deepEqual(await page.evaluate(() => window.test.calls.shift()), {
      type: "find_pcs",
      ip: "192.168.1.8",
      index: 8,
      network: "sample",
      direct: "192.168.1.69",
    });
    await btn("Add Device").click();
    await btn("Find Local Connect at 192.168.1.69").waitFor();
    assert.equal(await btn("Find Local Connect at 172.22.55.101").count(), 0);
    await page.getByLabel("Search network").selectOption({ index: 1 });
    await btn("Find Local Connect at 172.22.55.101").waitFor();
    assert.equal(await btn("Find Local Connect at 192.168.1.69").count(), 0);
    await page.keyboard.press("Escape");
    await page.evaluate(() =>
      window.test.update({
        network_devices: window.test.state.network_devices.filter(
          (d) => d.ip !== "192.168.1.69",
        ),
        nearby: [
          {
            id: "7K3M9P2DR6TY",
            ip: "192.168.1.69",
            local_ip: "192.168.1.8",
            name: "Team laptop",
            via: "Ethernet",
          },
        ],
      }),
    );
    await btn("Pair with Team laptop at 192.168.1.69").waitFor();
    assert.equal(await btn("Check Local Connect on 192.168.1.69").count(), 0);
    assert.deepEqual(await page.evaluate(() => window.test.calls), []);
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "ready-to-pair.png" });
    await page.evaluate(() =>
      window.test.update({
        network_devices: [],
        nearby: [
          {
            id: "7K3M9P2DR6TX",
            ip: "192.168.1.42",
            name: "Accounts PC",
            via: "Ethernet",
          },
          {
            id: "7K3M9P2DR6TY",
            ip: "192.168.1.58",
            name: "Reception",
            via: "Ethernet",
          },
          {
            id: "7K3M9P2DR6TZ",
            ip: "192.168.1.92",
            name: null,
            via: "Ethernet",
          },
        ],
      }),
    );
    await page.getByText("Accounts PC").waitFor();
    assert.equal(await page.evaluate(() => window.test.calls.length), 0);
    await fits();
    if (width === 460 || scale === 2)
      await page.screenshot({
        path: dir + "nearby-" + width + "-" + mode + ".png",
      });
    await btn("Pair with Accounts PC at 192.168.1.42").click();
    await page.getByRole("status").waitFor();
    assert.deepEqual(await page.evaluate(() => window.test.calls.shift()), {
      type: "begin",
      id: "7K3M9P2DR6TX",
      address: "192.168.1.42",
    });
    await btn("Dismiss").click();
    await page.evaluate(() => window.test.update({ nearby: [] }));
    await page.getByText("Looking for nearby PCs").waitFor();
    await btn("Add Device").click();
    assert.match(
      await page.getByLabel("Search network").inputValue(),
      /192\.168\.1\.8/,
    );
    await page.evaluate(() => {
      window.test.noReply = true;
    });
    await btn("Find PCs").click();
    await page.getByText(/No matching reply/).waitFor();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "no-reply.png" });
    // The laptop starts Local Connect after the original search ends.
    await page.evaluate(() =>
      window.test.update({
        nearby: [
          {
            id: "7K3M9P2DR6TY",
            ip: "192.168.1.62",
            name: "Wi-Fi laptop",
            via: "Ethernet",
            local_ip: "192.168.1.8",
          },
          {
            id: "7K3M9P2DR6TZ",
            ip: "172.22.48.2",
            name: "Guest VM",
            via: "Hyper-V",
            local_ip: "172.22.48.1",
          },
        ],
      }),
    );
    const liveList = page.getByRole("dialog").locator(".found-list");
    await liveList.getByText("Wi-Fi laptop").waitFor();
    assert.equal(await liveList.getByText("Guest VM").count(), 0);
    assert.equal(
      await page.evaluate(
        () => window.test.calls.filter((c) => c.type === "find_pcs").length,
      ),
      1,
    );
    await page.getByLabel("Local IP (optional)").fill("192.168.1.79");
    await btn("Find by IP").click();
    await page
      .getByText("No Local Connect reply from 192.168.1.79", { exact: false })
      .waitFor();
    assert.equal(await liveList.count(), 0);
    await page.getByLabel("Local IP (optional)").fill("192.168.1.62");
    await btn("Find by IP").click();
    await page.getByText(/Direct reply received/).waitFor();
    assert.equal(
      await page.evaluate(() => window.test.calls.at(-1).direct),
      "192.168.1.62",
    );
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "direct.png" });
    await liveList.getByText("Wi-Fi laptop").click();
    assert.equal(
      await page.getByLabel("Device ID").inputValue(),
      "7K3M-9P2D-R6TY",
    );
    assert.equal(
      await page.evaluate(
        () => window.test.calls.filter((c) => c.type === "begin").length,
      ),
      0,
    );
    await page.getByLabel("Device ID").fill("");
    await page.evaluate(() => {
      window.test.noReply = false;
      window.test.update({ nearby: [] });
    });
    await btn("Find PCs").click();
    const found = page.getByRole("button", { name: /7K3M-9P2D-R6TX/ });
    await found.waitFor();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "find.png" });
    await fits();
    await found.click();
    assert.equal(
      await page.getByLabel("Local IP (optional)").inputValue(),
      "192.168.1.42",
    );
    assert.equal(
      await page.getByLabel("Device ID").inputValue(),
      "7K3M-9P2D-R6TX",
    );
    assert.equal(
      await page.evaluate(() =>
        window.test.calls.some((c) =>
          ["network", "begin", "decide"].includes(c.type),
        ),
      ),
      false,
    );
    await page.getByLabel("Device ID").fill("7K3M-9P2D-R6TV");
    assert.equal(await page.getByLabel("Local IP (optional)").inputValue(), "");
    await page.getByLabel("Device ID").fill("7K3M-9P2D-R6TX@192.168.1.43");
    assert.equal(
      await page.getByLabel("Local IP (optional)").inputValue(),
      "192.168.1.43",
    );
    assert.equal(
      await page.getByLabel("Device ID").inputValue(),
      "7K3M-9P2D-R6TX",
    );
    await page.getByLabel("Local IP (optional)").fill("192.168.1.19");
    await page.getByLabel("Device ID").fill("abc");
    await page.keyboard.press("Enter");
    await page.getByRole("alert").waitFor();
    assert.equal(
      await page.evaluate(
        () => window.test.calls.find((c) => c.type === "begin").address,
      ),
      "192.168.1.19",
    );
    await fits();
    await page.keyboard.press("Escape");
    await page.evaluate(() =>
      window.test.update({ lan: false, outbound: false }),
    );
    await btn("Add Device").click();
    await page.getByLabel("Device ID").fill("123456789012");
    await btn("Continue").click();
    await page.getByText(/No matching reply/).waitFor();
    await page.getByLabel("Device ID").fill("7K3M9P2DR6TX");
    await btn("Continue").click();
    await page.getByRole("alert").waitFor();
    assert.equal(
      await page.evaluate(
        () =>
          window.test.calls.filter((c) => c.type === "begin").at(-1).address,
      ),
      "192.168.1.42",
    );
    await page.getByLabel("Device ID").fill("7K3M9P2DR6TW");
    await page.getByLabel("Local IP (optional)").fill("172.22.48.2");
    assert(await btn("Continue").isEnabled());
    await page.getByText(/Incoming access stays off here/).waitFor();
    await fits();
    await page.keyboard.press("Escape");
    await page.evaluate(() =>
      window.test.update({
        pair: {
          request: "outgoing",
          incoming: false,
          id: "7K3M9P2DR6TW",
          name: "Personal Laptop",
          code: "7365 2198",
          step: "verify",
          remaining_ms: 29500,
        },
      }),
    );
    await btn("Codes match").waitFor();
    await page
      .getByRole("timer")
      .filter({ hasText: /^(30|29)s left$/ })
      .waitFor();
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "verify.png" });
    await page.evaluate(() =>
      window.test.update({
        pair: {
          ...window.test.state.pair,
          step: "waiting",
          remaining_ms: 9200,
        },
      }),
    );
    await page.getByText(/Waiting for/).waitFor();
    await page.locator('.pair-timer[data-urgent="true"]').waitFor();
    await fits();
    await page.evaluate(() =>
      window.test.update({
        pair: null,
        notice: "Access was denied or the request expired.",
        retry_pairing: true,
      }),
    );
    await btn("Retry").click();
    assert.equal(
      await page.getByLabel("Device ID").inputValue(),
      "7K3M9P2DR6TW",
    );
    assert.equal(
      await page.getByLabel("Local IP (optional)").inputValue(),
      "172.22.48.2",
    );
    await page.keyboard.press("Escape");
    await page.evaluate(() =>
      window.test.update({ lan: true, notice: null, retry_pairing: false }),
    );
    await btn("My ID").click();
    await page.getByText("7K3M-9P2D-R6TW").waitFor();
    await page.getByText("QR expires in 5:00").waitFor();
    await page.getByText("172.22.48.1/20").waitFor();
    await page.getByText("192.168.1.8/24").waitFor();
    await page.getByRole("dialog").getByText("Trust & remember").waitFor();
    await btn("Check firewall on Ethernet 192.168.1.8").click();
    await page.getByText(/No inbound UDP rule found/).waitFor();
    await page.getByText(/Local-Connect-Portable.exe/).waitFor();
    await fits();
    await page.keyboard.press("Escape");
    await btn("My ID").click();
    await page.getByText("QR expires in 5:00").waitFor();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "identity.png" });
    await btn("Copy ID and IP for Hyper-V 172.22.48.1").click();
    assert.deepEqual(await page.evaluate(() => window.test.calls.at(-1)), {
      type: "copy_address",
      ip: "172.22.48.1",
    });
    await page.getByRole("dialog").getByText("Trust & remember").click();
    await btn("Copy ID and IP for Ethernet 192.168.1.8").click();
    assert.deepEqual(await page.evaluate(() => window.test.calls.at(-1)), {
      type: "copy_address",
      ip: "192.168.1.8",
    });
    await page.evaluate(() =>
      window.test.update({
        adapters: window.test.state.adapters.map((a) =>
          a.kind === "Ethernet"
            ? { ...a, enabled: false, listening: false }
            : a,
        ),
      }),
    );
    await fits();
    await page.keyboard.press("Escape");
    await btn("Settings").click();
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "networks.png" });
    await page.evaluate(() =>
      window.test.update({
        last_session: {
          host: false,
          format: "1920 × 1080 · H.264",
          seconds: 123,
          frames: 5500,
          average: 44.7,
          best_five: 59.8,
          pointer_used: true,
          keyboard_used: true,
          sent_text: 1,
          received_text: 2,
          sent_files: 3,
          received_files: 4,
        },
      }),
    );
    await page.getByText("Best 5 seconds · 59.8 FPS").waitFor();
    await page.getByText("Input sent · Mouse, Keyboard").waitFor();
    await page.getByText("Files · 3 sent · 4 received").waitFor();
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "last-session.png" });
    await page.getByRole("dialog").getByText("Trust & remember").click();
    await btn("Forget LAN").waitFor();
    await page.getByLabel("Find nearby PCs automatically").uncheck();
    assert.equal(
      await page.evaluate(() => window.test.state.automatic_discovery),
      false,
    );
    await page.getByLabel("Find nearby PCs automatically").check();
    await btn("Forget all remembered LANs (1)").click();
    await page.getByRole("dialog").getByText("Trust & remember").waitFor();
    await page.getByRole("dialog").getByText("Trust & remember").click();
    await btn("Forget LAN").waitFor();
    await page.getByLabel("Pause incoming access").check();
    await btn("Done").click();
    await page.getByText("Incoming access paused").waitFor();
    await page.evaluate(() =>
      window.test.update({
        paused: false,
        devices: [
          {
            name: "Design PC",
            status: "Online",
            grant: "a",
            id: "7K3M5Q7P3TW1",
          },
          {
            name: "Living Room",
            status: "Offline",
            last_ip: "172.22.48.1",
            grant: "b",
            id: "7K3M5Q7P3TW2",
          },
          {
            name: "Office PC",
            status: "Locked",
            last_ip: "192.168.1.52",
            grant: "c",
            id: "7K3M5Q7P3TW3",
          },
          {
            name: "Personal Laptop",
            status: "Online",
            grant: "d",
            id: "7K3M5Q7P3TW4",
          },
          { name: "Studio", status: "Busy", grant: "e", id: "7K3M5Q7P3TW5" },
        ],
      }),
    );
    await page.getByText("Personal Laptop").waitFor();
    await fits();
    await page.locator("#row-c").dblclick();
    await page.getByText("Windows sign-in", { exact: true }).waitFor();
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "locked.png" });
    assert.equal(
      await page.evaluate(() =>
        window.test.calls.some((c) => c.type === "windows_sign_in"),
      ),
      false,
    );
    await btn("Open Remote Desktop").click();
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    assert.deepEqual(await page.evaluate(() => window.test.calls.at(-1)), {
      type: "windows_sign_in",
      grant: "c",
      address: "192.168.1.52",
    });
    const deviceStatus = (status) =>
      page.evaluate((value) => {
        window.test.state.devices.find((d) => d.grant === "c").status = value;
        window.test.update({});
      }, status);
    await page.locator("#row-c").press("Enter");
    await btn("Open Remote Desktop").waitFor();
    await deviceStatus("Online");
    await btn("Connect").waitFor();
    assert.equal(await btn("Open Remote Desktop").count(), 0);
    await btn("Cancel").click();
    await deviceStatus("Locked");
    await page.locator("#row-d").click();
    if (width === 460 || scale === 2)
      await page.screenshot({
        path: dir + "devices-" + width + "-" + scale + "x.png",
      });
    await page.keyboard.press("Enter");
    await btn("Edit Office PC").click();
    await page.getByLabel("Device name").fill("L".repeat(64));
    await page.keyboard.press("Enter");
    await page.getByText("L".repeat(64)).waitFor();
    await fits();
    await btn("Remove Studio").click();
    await btn("Remove").click();
    assert.equal(await page.locator("#row-e").count(), 0);
    assert.equal(
      await page.evaluate(
        () => window.test.calls.filter((c) => c.type === "open").length,
      ),
      1,
    );
    await page.locator("#row-b").dblclick();
    await page.getByText("Reconnect", { exact: true }).waitFor();
    const ip = page.getByLabel("Local IP", { exact: true });
    assert.equal(await ip.inputValue(), "172.22.48.1");
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "reconnect.png" });
    await ip.fill("172.22.48.999");
    await btn("Connect").click();
    await page.getByRole("alert").waitFor();
    await ip.fill("172.22.48.3");
    await btn("Connect").click();
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    assert.deepEqual(await page.evaluate(() => window.test.calls.at(-1)), {
      type: "open",
      grant: "b",
      address: "172.22.48.3",
    });
    await page.evaluate(() =>
      window.test.update({
        devices: window.test.state.devices.map((d) =>
          d.grant === "b" ? { ...d, nearby_ip: "192.168.1.45" } : d,
        ),
      }),
    );
    await page.locator("#row-b").getByText("Nearby").waitFor();
    await page.locator("#row-b").dblclick();
    assert.deepEqual(
      await page.evaluate(() =>
        window.test.calls.filter((c) => c.type === "open").at(-1),
      ),
      {
        type: "open",
        grant: "b",
        address: "192.168.1.45",
      },
    );
    await page.evaluate(() =>
      window.test.update({
        active: {
          name: "Design PC",
          grant: "a",
          host: false,
          phase: "Connected",
        },
      }),
    );
    await btn("Show remote desktop").waitFor();
    await fits();
    await btn("Show remote desktop").click();
    assert.deepEqual(await page.evaluate(() => window.test.calls.at(-1)), {
      type: "open",
      grant: "a",
    });
    await page.evaluate(() => window.test.update({ active: null }));
    await page.evaluate(() =>
      window.test.update({
        pair: {
          request: "x",
          incoming: true,
          id: "7K3M5Q7P3TW1",
          name: "Design PC",
          code: "7365 2198",
          step: "verify",
          remaining_ms: 58700,
        },
      }),
    );
    await btn("Deny").waitFor();
    assert.equal(
      await page.evaluate(() => document.activeElement.textContent),
      "Deny",
    );
    await fits();
    if (width === 460 && scale === 1)
      await page.screenshot({ path: dir + "consent.png" });
    await page.evaluate(() =>
      window.test.update({
        pair: {
          ...window.test.state.pair,
          step: "waiting",
          remaining_ms: 8900,
        },
      }),
    );
    await page.getByText("Codes match", { exact: true }).waitFor();
    await fits();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    assert.equal(
      await page.evaluate(() => window.test.calls.at(-1).yes),
      false,
    );
    if (width === 460 && scale === 1) {
      await page.getByText("Incoming connections may be blocked").waitFor();
      await page.evaluate(() => {
        window.test.rule = "present";
        window.dispatchEvent(new Event("focus"));
      });
      await page
        .getByText("Incoming connections may be blocked")
        .waitFor({ state: "hidden" });
      await btn("Settings").click();
      await btn("Forget LAN").click();
      await btn("Done").click();
      await btn("Trust & remember").click();
      await btn("Trust & remember").waitFor({ state: "hidden" });
      console.log(
        "Confirmed automatic firewall hint refresh and one-time LAN setup from Devices.",
      );
    }
    await page.close();
    console.log(
      "PASS",
      width,
      scale,
      mode,
      "discovery, direct IP, LAN memory, consent, reconnect, locked PC sign-in, unlock, show viewer, statistics",
    );
  }
  assert.deepEqual(errors, []);
} finally {
  if (browser) await browser.close();
  await server.close();
}
