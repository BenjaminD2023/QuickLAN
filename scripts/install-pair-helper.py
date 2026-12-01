"""Install this workflow's desktop package on its disposable interoperability runner."""
import os
import pathlib
import subprocess
import sys

if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    sys.exit("A disposable GitHub-hosted runner is required")
packages = pathlib.Path("pair/package")
scratch = pathlib.Path(os.environ["RUNNER_TEMP"])
def only(items):
    [path] = items
    return path

if sys.platform == "win32":
    installer = only(packages.rglob("*.exe")).resolve()
    installed = scratch / "QuickLAN-pair"
    subprocess.run([installer, "/S", f"/D={installed}"], check=True, timeout=180)
    engine = installed / "resources/engine/quicklan-engine.exe"
elif sys.platform == "darwin":
    mount = scratch / "pair-mount"
    mount.mkdir()
    image = only(packages.rglob("*.dmg"))
    subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image], check=True)
    try:
        app = only(mount.glob("*.app"))
        installed = scratch / app.name
        subprocess.run(["ditto", app, installed], check=True)
        engine = installed / "Contents/Resources/resources/engine/quicklan-engine"
    finally:
        subprocess.run(["hdiutil", "detach", mount], check=True)
else:
    deb = only(packages.rglob("*.deb")).resolve()
    subprocess.run(["sudo", "apt-get", "update", "-qq"], check=True)
    subprocess.run(["sudo", "apt-get", "install", "-y", "pkexec", deb], check=True, timeout=480)
    name = subprocess.check_output(["dpkg-deb", "--field", deb, "Package"], text=True).strip()
    files = subprocess.check_output(["dpkg", "-L", name], text=True).splitlines()
    engine = only(pathlib.Path(f) for f in files if f.endswith("/resources/engine/quicklan-engine"))

engine = engine.resolve(strict=True)
with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
    env.write(f"PAIR_ENGINE={engine}\n")
print(f"Installed helper: {engine}")
