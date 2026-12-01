import { readFileSync } from "node:fs";
import { describe, it, expect } from "vitest";
import { errorText } from "../src/lib/i18n";
describe("frontend trust boundary", () => {
  it("permits the main window to invoke both desktop firewall controls", () => {
    const capability = JSON.parse(
      readFileSync("src-tauri/capabilities/main.json", "utf8"),
    );
    const build = readFileSync("src-tauri/build.rs", "utf8");
    for (const command of ["get_firewall_status", "set_firewall_enabled"]) {
      expect(capability.permissions).toContain(
        "allow-" + command.replaceAll("_", "-"),
      );
      expect(build).toContain(`"${command}"`);
    }
  });

  it("does not display raw backend errors or bearer tokens", () => {
    for (const value of [
      "quicklan1:private-bearer",
      "network_secret=not-for-ui",
      { message: "private value" },
      new Error("private value"),
    ])
      expect(errorText(value)).not.toContain("private");
  });
});
