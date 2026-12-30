"""Static package checks. Requires tree-sitter and tree-sitter-powershell."""
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile

import tree_sitter
import tree_sitter_powershell

root = Path(__file__).resolve().parents[1]
os.chdir(root)
for script in ("linux/package-deb.sh", "macos/package-app.sh"):
    subprocess.run(["bash", "-n", "packaging/" + script], check=True)
subprocess.run(["desktop-file-validate", "packaging/linux/neardesk.desktop"], check=True)

# Exercise layout with a stand-in only. Never sign or run this bundle.
with tempfile.TemporaryDirectory(dir="target") as stage:
    stand_in = Path(stage, "neardesk")
    stand_in.write_text("layout test only")
    bundle = Path(stage, "NearDesk.app")
    subprocess.run(["bash", "packaging/macos/package-app.sh"],
                   env=dict(os.environ, NEARDESK_DIST=stage, NEARDESK_BIN=str(stand_in), ADHOC_SIGN="0"),
                   check=True)
    contents = bundle / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    assert info["CFBundleName"] == info["CFBundleDisplayName"] == "NearDesk"
    assert info["CFBundleIdentifier"] == "org.neardesk.desktop"
    assert info["CFBundleIconFile"] == "NearDesk.icns"
    assert info["CFBundlePackageType"] == "APPL"
    assert info["NSScreenCaptureUsageDescription"]
    assert info["LSMinimumSystemVersion"] == "14.0"
    assert info["CFBundleExecutable"] == "neardesk"
    assert os.access(contents / "MacOS" / info["CFBundleExecutable"], os.X_OK)
    icon = (contents / "Resources" / info["CFBundleIconFile"]).read_bytes()
    assert icon[:4] == b"icns" and int.from_bytes(icon[4:8], "big") == len(icon)
    assert (contents / "Resources/USER-GUIDE.md").is_file()

source = Path("packaging/windows/package-zip.ps1").read_bytes()
parser = tree_sitter.Parser(tree_sitter.Language(tree_sitter_powershell.language()))
assert not parser.parse(source).root_node.has_error
for token in (b"neardesk.exe", b"USER-GUIDE.md", b"README.md",
              b"Compress-Archive", b"NearDesk-windows.zip", b"$LASTEXITCODE"):
    assert token in source
print("Package structure and script checks passed")
