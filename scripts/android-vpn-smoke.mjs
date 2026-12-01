// Installed APK on a disposable Android emulator, paired with the real Linux TUN
// engine. Run with the OS VPN consent dialog and the ordinary invitation UI.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { once } from "node:events";
import { isIPv4 } from "node:net";
import { setTimeout as delay } from "node:timers/promises";
import { _android } from "playwright";

const hex = (bytes) => randomBytes(bytes).toString("hex");
const { privateKey, publicKey } = generateKeyPairSync("ed25519");
const network = {
  id: hex(16),
  label: "Android and Linux",
  subnet: "10.245.173.0/24",
  policy: "assisted",
  bootstrap: [
    {
      endpoint:
        "iroh://" +
        Buffer.from(
          publicKey.export({ format: "jwk" }).x,
          "base64url",
        ).toString("hex"),
      operator: "n0 public network",
    },
  ],
};
const credential = hex(32);
const invitation =
  "quicklan1:" +
  Buffer.from(
    JSON.stringify({
      version: 1,
      protocol: "easytier-2.6.4-quicklan1",
      network,
      credential,
    }),
  ).toString("base64url");

async function* replies(stdout) {
  let buffer = Buffer.alloc(0);
  for await (const chunk of stdout) {
    buffer = Buffer.concat([buffer, chunk]);
    while (buffer.length >= 4) {
      const size = buffer.readUInt32BE(0);
      assert(size > 0 && size <= 1048576, "Unexpected engine frame");
      if (buffer.length < 4 + size) break;
      yield JSON.parse(buffer.subarray(4, 4 + size).toString());
      buffer = buffer.subarray(4 + size);
    }
  }
}

async function checkAndroid(device, hostIp) {
  const webView = await device.webView(
    { pkg: "io.quicklan.android" },
    { timeout: 60000 },
  );
  const page = await webView.page();
  page.setDefaultTimeout(30000);
  await page
    .getByRole("button", { name: "Join with invitation", exact: true })
    .first()
    .click();
  await page.getByLabel("Invitation token").fill(invitation);
  await page
    .getByRole("button", { name: "Review invitation", exact: true })
    .click();
  await page.getByRole("checkbox", { name: /I trust/ }).check();
  await page.getByRole("checkbox", { name: /Allow n0/ }).check();
  await page
    .getByRole("button", { name: "Join and connect", exact: true })
    .click();
  await device.tap(
    { pkg: "com.android.vpndialogs", res: "android:id/button1" },
    { timeout: 30000 },
  );
  await page
    .getByText("Connected", { exact: true })
    .waitFor({ timeout: 120000 });
  const hostRow = page.getByRole("button", { name: /Linux host/ });
  await hostRow.waitFor();
  const guestIp = (await page.locator(".virtual-ip").innerText()).trim();
  assert(
    isIPv4(guestIp) && guestIp.startsWith("10.245.173.") && guestIp !== hostIp,
  );
  const addresses = () =>
    device.shell("ip -o -4 addr show").then((buf) => buf.toString());
  assert(
    (await addresses()).includes(" " + guestIp + "/24"),
    "Missing Android VPN interface",
  );

  for (const transport of ["TCP", "UDP"]) {
    const payload = hex(32);
    const flag = transport === "UDP" ? "-u" : "";
    const result = await device.shell(
      `printf %s ${payload} | toybox nc -4 -n ${flag} -w 4 -W 4 -q 2 ${hostIp} 39191`,
    );
    assert.equal(
      result.toString(),
      payload,
      transport + " application echo failed",
    );
    console.log(
      transport +
        " 64-byte echo passed from an Android process through its VPN to Linux",
    );
  }

  const pathBeforePing = await hostRow.locator(".peer-path").innerText();
  const ping = await device.shell(`ping -n -c 15 -i 0.3 -w 18 ${hostIp}`);
  const text = ping.toString();
  const times = [...text.matchAll(/time[=<]([0-9.]+)\s*ms/g)]
    .map((match) => Number(match[1]))
    .sort((a, b) => a - b);
  assert(times.length > 0, "No Android ICMP round trips");
  console.log(
    JSON.stringify({
      measurement: "Android emulator to its Linux runner over QuickLAN",
      protocol: "ICMP",
      path_before: pathBeforePing,
      path_after: await hostRow.locator(".peer-path").innerText(),
      sent: 15,
      received: times.length,
      loss_percent: (100 * (15 - times.length)) / 15,
      median_ms:
        times.length % 2
          ? times[times.length >> 1]
          : (times[times.length / 2 - 1] + times[times.length / 2]) / 2,
      p95_ms: times[Math.ceil(times.length * 0.95) - 1],
    }),
  );
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await page.getByText("Disconnected", { exact: true }).waitFor();
  for (
    let i = 0;
    i < 20 && (await addresses()).includes(" " + guestIp + "/24");
    i++
  )
    await delay(250);
  assert(
    !(await addresses()).includes(" " + guestIp + "/24"),
    "Android VPN route survived disconnect",
  );
}

async function main() {
  const [device] = await _android.devices();
  assert(
    device && device.serial() === "emulator-5554",
    "A disposable CI emulator is required",
  );
  const linux = spawn("sudo", ["-n", process.argv[2], "--stdio-lab"], {
    stdio: ["pipe", "pipe", "inherit"],
  });
  const send = (message) => {
    const body = Buffer.from(JSON.stringify(message));
    const header = Buffer.alloc(4);
    header.writeUInt32BE(body.length);
    linux.stdin.write(Buffer.concat([header, body]));
  };
  linux.stdin.on("error", () => {}); // A closed helper is checked through its reply stream.
  let heartbeat;
  let server;
  try {
    const stream = replies(linux.stdout);
    assert.equal((await stream.next()).value?.event, "ready");
    send({
      operation: "start",
      protocol: 1,
      session_id: hex(16),
      nickname: "Linux host",
      network,
      credential,
      host_key: Buffer.from(
        privateKey.export({ format: "jwk" }).d,
        "base64url",
      ).toString("hex"),
    });
    const state = (await stream.next()).value;
    assert.equal(
      state?.event,
      "state",
      "Linux TUN setup failed: " + state?.code,
    );
    assert.equal(
      state.virtual_ip,
      "10.245.173.1",
      "Unexpected Internet host address",
    );
    heartbeat = setInterval(
      () => send({ operation: "status", protocol: 1 }),
      1000,
    );
    const monitor = (async () => {
      for await (const event of stream) {
        assert.equal(
          event.event,
          "state",
          "Linux engine stopped: " + event.code,
        );
      }
      throw new Error("Linux host exited early");
    })();
    // Suppress an unhandled rejection during teardown after the Android checks complete.
    monitor.catch(() => {});
    server = spawn(
      "python3",
      [
        "scripts/service-probe.py",
        "server",
        "--address",
        state.virtual_ip,
        "--seconds",
        "300",
      ],
      { stdio: ["ignore", "pipe", "inherit"] },
    );
    await Promise.race([
      once(server.stdout, "data"),
      once(server, "exit").then(() => {
        throw new Error("Linux echo server failed");
      }),
    ]);
    await Promise.race([checkAndroid(device, state.virtual_ip), monitor]);
  } finally {
    clearInterval(heartbeat);
    server?.kill();
    linux.stdin.end();
    await device.close();
  }
}
main().catch((error) => {
  // The invitation is ephemeral but remains a bearer secret while this job runs.
  console.error(
    String(error).replace(/quicklan1:[A-Za-z0-9_-]+/g, "[invitation]"),
  );
  process.exitCode = 1;
});
