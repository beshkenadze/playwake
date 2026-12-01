#!/usr/bin/env python3
"""Package an unencrypted iOS app for personal signing by AltStore or SideStore."""
import json
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile


# Xcode's distribution signing may add these. Personal signing recreates the
# identity and default keychain group for the installer's own development team.
SIGNING_ENTITLEMENTS = {
    "application-identifier",
    "beta-reports-active",
    "com.apple.developer.team-identifier",
    "get-task-allow",
    "keychain-access-groups",
}
MACHO_MAGIC = {bytes.fromhex(value) for value in (
    "feedface", "feedfacf", "cefaedfe", "cffaedfe", "cafebabe", "bebafeca", "cafebabf", "bfbafeca",
)}


def inspect_and_strip_signature(binary):
    with binary.open("rb") as stream:
        if stream.read(4) not in MACHO_MAGIC:
            return
    layout = subprocess.check_output(["xcrun", "otool", "-l", binary], text=True)
    if any(int(value) != 0 for value in re.findall(r"^\s*cryptid\s+(\d+)", layout, re.M)):
        sys.exit(f"{binary.name}: encrypted binaries cannot be repackaged for personal signing")
    check = subprocess.run(["codesign", "-d", binary], capture_output=True)
    if check.returncode:
        if b"not signed at all" in check.stderr:
            return
        sys.exit(check.stderr.decode(errors="replace"))
    signed = subprocess.run(["codesign", "-d", "--xml", "--entitlements", "-", binary], capture_output=True, check=True)
    if signed.stdout:
        entitlements = plistlib.loads(signed.stdout)
        extra = entitlements.keys() - SIGNING_ENTITLEMENTS
        identity = entitlements.get("application-identifier")
        groups = entitlements.get("keychain-access-groups", [])
        if extra or any(group != identity for group in groups):
            sys.exit(f"{binary.name}: unsupported personal-signing entitlements: {', '.join(sorted(extra or {'keychain-access-groups'}))}")
    subprocess.run(["codesign", "--remove-signature", binary], check=True)


def package(app, output):
    with (app / "Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    if info.get("CFBundleSupportedPlatforms") != ["iPhoneOS"]:
        sys.exit("Expected a build for physical iPhone and iPad devices")
    if any(app.rglob("*.appex")) or any(app.rglob("*.app")):
        sys.exit("App extensions and nested apps need a separate personal-signing compatibility check")
    metadata = {
        "bundleIdentifier": info["CFBundleIdentifier"],
        "version": info["CFBundleShortVersionString"],
        "buildVersion": info["CFBundleVersion"],
        "minOSVersion": info["MinimumOSVersion"],
        "appPermissions": {
            "entitlements": [],
            "privacy": {key: value for key, value in info.items() if key.endswith("UsageDescription")},
        },
    }
    if metadata["bundleIdentifier"] != "app.bshk.playwake":
        sys.exit("Unexpected Playwake bundle identifier")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="playwake-ipa-") as temporary:
        payload = Path(temporary) / "Payload"
        staged = payload / "Playwake.app"
        shutil.copytree(app, staged, symlinks=True)
        for path in staged.rglob("*"):
            if path.is_file() and not path.is_symlink():
                inspect_and_strip_signature(path)
        for signature in list(staged.rglob("_CodeSignature")):
            shutil.rmtree(signature)
        for profile in staged.rglob("embedded.mobileprovision"):
            profile.unlink()
        subprocess.run(["ditto", "-c", "-k", "--norsrc", "--keepParent", payload, output], check=True)
    (output.parent / "ios-app.json").write_text(json.dumps(metadata, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Usage: package-sideload-ipa.py Playwake.app Playwake-VERSION.ipa")
    package(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
