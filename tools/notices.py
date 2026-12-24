"""Refresh the bundled dependency index using the active Cargo target."""
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1]
output = subprocess.check_output(
    ["cargo", "tree", "--locked", "--edges", "normal", "--prefix", "none",
     "--format", "{p}|{l}", "--no-dedupe"],
    cwd=root, encoding="utf-8"
)
rows = sorted({line.strip() for line in output.splitlines()
               if "|" in line and not line.startswith("gabi-toolbox-")})
text = """# Third-party notices

Gabi's Toolbox includes IBM Plex Sans by IBM Corp. under the SIL Open Font License 1.1.
The complete font notice is bundled in assets/fonts/LICENSE.txt.

## Rust components

Generated from Cargo.lock for the release target with tools/notices.py.

| Component | License |
| --- | --- |
"""
for line in rows:
    component, license_name = line.split("|", 1)
    text += f"| {component} | {license_name} |\n"
(root / "THIRD-PARTY-NOTICES.md").write_text(text, encoding="utf-8")

