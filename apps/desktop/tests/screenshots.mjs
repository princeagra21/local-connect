// Screenshots of the compiled app. Only the IPC data is synthetic. This
// never connects to a LAN, reads the user's profile or changes the UI styles.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export async function captureScreens(page, mode, fits) {
  const output = fileURLToPath(
    new URL("../../../docs/images/", import.meta.url),
  );
  mkdirSync(output, { recursive: true });
  const capture = async (view) => {
    await page.evaluate(() => document.fonts.ready);
    await fits();
    await page.screenshot({
      path: join(output, view + "-" + mode + ".png"),
      animations: "disabled",
    });
    console.log("Captured", view, mode);
  };
  const studio = {
    id: "4R8WF9K2J7PH",
    name: "Studio PC",
    ip: "192.168.50.24",
    via: "Wi-Fi",
    local_ip: "192.168.50.12",
  };
  await page.evaluate((peer) => {
    const [vm, lan] = window.test.state.adapters;
    window.test.rule = "present";
    window.test.update({
      name: "Work laptop",
      adapters: [
        {
          ...lan,
          ip: peer.local_ip,
          kind: "Wi-Fi",
          alias: "Wi-Fi",
          enabled: true,
          listening: true,
          automatic: true,
          profile: "Local",
        },
        vm,
      ],
      nearby: [peer],
      network_devices: [
        {
          name: "Desk laptop",
          ip: "192.168.50.18",
          via: "Wi-Fi",
          local_ip: peer.local_ip,
          reachable: true,
          permanent: false,
        },
        {
          name: "Media PC",
          ip: "192.168.50.32",
          via: "Wi-Fi",
          local_ip: peer.local_ip,
          reachable: true,
          permanent: false,
        },
        {
          name: "Windows Lab",
          ip: "172.22.48.10",
          via: "Hyper-V",
          local_ip: vm.ip,
          reachable: false,
          permanent: true,
        },
      ],
    });
  }, studio);
  await page.getByText(studio.name, { exact: true }).waitFor();
  await page.getByRole("heading", { name: "Devices" }).click();
  await capture("discover");
  await page.evaluate(
    (peer) =>
      window.test.update({
        pair: {
          request: "example",
          incoming: false,
          name: peer.name,
          id: peer.id,
          code: "8426 9153",
          step: "verify",
          remaining_ms: 58000,
        },
      }),
    studio,
  );
  await page.getByRole("button", { name: "Codes match" }).waitFor();
  await capture("verify");
  await page.evaluate(
    (peer) =>
      window.test.update({
        pair: null,
        nearby: [],
        network_devices: [],
        active: {
          grant: "studio",
          name: peer.name,
          phase: "Connected",
          host: false,
        },
        devices: [
          { name: peer.name, grant: "studio", id: peer.id, status: "Online" },
          {
            name: "Desk laptop",
            grant: "desk",
            id: "0D7R6WKJ12C8",
            status: "Online",
          },
          {
            name: "Windows Lab",
            grant: "lab",
            id: "62RCW942H35X",
            status: "Online",
          },
          {
            name: "Media PC",
            grant: "media",
            id: "WJ0P4V4XB4Q9",
            status: "Locked",
          },
          {
            name: "Travel laptop",
            grant: "travel",
            id: "1SD0QGDAJD7H",
            status: "Offline",
          },
        ],
      }),
    studio,
  );
  await page.getByRole("button", { name: "Disconnect" }).waitFor();
  await page.locator("#row-studio").click();
  await capture("connected");
}
