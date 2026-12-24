"""Inspect a universal Store app without launching it or touching the installed app."""
import os
from pathlib import Path
import plistlib
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
MAC = ROOT / "packaging/macos"
BUNDLE_ID = "dev.zigzag.studio"


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def plist(path):
    return plistlib.loads(path.read_bytes())


def distribution_entitlements(profile, team):
    from datetime import datetime, timezone

    require(team in profile["TeamIdentifier"], "Unexpected provisioning team")
    require(profile["ExpirationDate"].replace(tzinfo=timezone.utc) > datetime.now(timezone.utc),
            "Expired profile")
    require("ProvisionedDevices" not in profile and not profile.get("ProvisionsAllDevices"),
            "Expected a Mac App Store distribution profile")
    allowed = profile["Entitlements"]
    require(not allowed.get("com.apple.security.get-task-allow") and not allowed.get("get-task-allow"),
            "Debugging enabled in profile")
    app_id = allowed["com.apple.application-identifier"]
    require(app_id in [f"{p}.{BUNDLE_ID}" for p in profile["ApplicationIdentifierPrefix"]],
            "Expected an explicit App ID for ZigZag")
    require(allowed["com.apple.developer.team-identifier"] == team, "Wrong team entitlement")
    return {
        **plist(MAC / "store.entitlements"),
        "com.apple.application-identifier": app_id,
        "com.apple.developer.team-identifier": team,
    }


def verify(app, signed):
    import re

    contents = app / "Contents"
    info = plist(contents / "Info.plist")
    version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
    require(info["CFBundleIdentifier"] == BUNDLE_ID, "Unexpected bundle ID")
    require(info.get("ITSAppUsesNonExemptEncryption") is False,
            "Review the Mac Store encryption declaration")
    require(info["CFBundleShortVersionString"] == version, "Version differs from Cargo.toml")
    require(info["CFBundleVersion"] == os.environ.get("MAC_STORE_BUILD_NUMBER", "1"),
            "Unexpected build number")
    exe = contents / "MacOS/zigzag-studio"
    require(info["CFBundleExecutable"] == exe.name and list(exe.parent.iterdir()) == [exe]
            and os.access(exe, os.X_OK), "Expected only the desktop editor executable")
    resources = contents / "Resources"
    for name in ("AppIcon.icns", "fonts/fonts.json", "LICENSE", "NOTICE", "THIRD-PARTY-NOTICES.md"):
        require((resources / name).stat().st_size, f"Missing {name}")
    require(plist(resources / "PrivacyInfo.xcprivacy") == plist(MAC / "PrivacyInfo.xcprivacy"),
            "Unexpected privacy manifest")
    subprocess.run(["lipo", exe, "-verify_arch", "arm64", "x86_64"], check=True)
    subprocess.run(["codesign", "--verify", "--strict", "--deep", app], check=True)
    # App Review turns away a binary that so much as names one of these. nm -u
    # lists what each half links to: CGS… and SLS… are the window server's
    # private calls (winit's blur was one: see vendor/README.md).
    linked = subprocess.check_output(["nm", "-u", "-arch", "all", exe], text=True)
    private = sorted(set(re.findall(r"^\s*_((?:CGS|SLS)[A-Z]\w*)", linked, re.M)))
    require("_objc_msgSend" in linked, "Couldn't read what the app links to")
    require(not private, f"Private macOS calls: {', '.join(private)}")
    expected = plist(MAC / "store.entitlements")
    require(expected.get("com.apple.security.app-sandbox") is True, "Missing App Sandbox")
    if signed:
        profile = subprocess.check_output(["security", "cms", "-D", "-i", contents / "embedded.provisionprofile"])
        profile = plistlib.loads(profile)
        expected = distribution_entitlements(profile, os.environ["MAC_STORE_TEAM_ID"])
        from tempfile import TemporaryDirectory
        with TemporaryDirectory() as tmp:
            prefix = Path(tmp) / "cert"
            subprocess.run(["codesign", "-d", f"--extract-certificates={prefix}", app], check=True)
            require((Path(tmp) / "cert0").read_bytes() in profile["DeveloperCertificates"],
                    "The profile does not include the app signing certificate")
    for arch in ("arm64", "x86_64"):
        actual = subprocess.check_output(["codesign", "-d", "--arch", arch, "--entitlements", "-", "--xml", app])
        require(plistlib.loads(actual) == expected, f"Unexpected {arch} entitlements")
    print(f"Verified universal ZigZag {version} ({info['CFBundleVersion']})")


if __name__ == "__main__":
    app = ROOT / "dist/mac-app-store/ZigZag.app"
    if sys.argv[1:] == ["--prepare"]:
        profile = plistlib.loads(subprocess.check_output(
            ["security", "cms", "-D", "-i", app / "Contents/embedded.provisionprofile"]))
        entitlements = distribution_entitlements(profile, os.environ["MAC_STORE_TEAM_ID"])
        sys.stdout.buffer.write(plistlib.dumps(entitlements))
    elif sys.argv[1:] in ([], ["--signed"]):
        verify(app, len(sys.argv) > 1)
    else:
        raise SystemExit("Usage: python3 check-store.py [--prepare | --signed]")
