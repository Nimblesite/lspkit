"""Fill the Rust crate licenses the release SBOM leaves blank.

[REL-LICENSES] syft's CycloneDX SBOM carries no license for a Rust crate. This
reads every crate's SPDX expression from `cargo metadata` and writes it into the
SBOM in place, warning on any crate it cannot fill.

Usage: python3 scripts/licenses.py <sbom.cdx.json>
"""

import json
import subprocess
import sys
from pathlib import Path

RUST_CRATE = "rust-crate"


def crate_licenses() -> dict[tuple[str, str], str]:
    """Map every crate in the resolved graph to its SPDX license expression."""
    metadata_json = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--all-features"],  # noqa: S607
        capture_output=True,
        check=True,
        text=True,
    ).stdout
    packages = json.loads(metadata_json)["packages"]
    return {(p["name"], p["version"]): p["license"] for p in packages if p.get("license")}


def component_type(component: dict) -> str:
    """Return syft's package type for one SBOM component."""
    properties = component.get("properties", [])
    return next((p["value"] for p in properties if p["name"] == "syft:package:type"), "")


def fill(path: str) -> None:
    """Fill blank Rust crate licenses in a CycloneDX SBOM in place."""
    document = json.loads(Path(path).read_text(encoding="utf-8"))
    crates = crate_licenses()
    missing = []
    for component in document.get("components", []):
        if component.get("licenses") or component_type(component) != RUST_CRATE:
            continue
        expression = crates.get((component.get("name", ""), component.get("version", "")))
        if expression:
            component["licenses"] = [{"expression": expression}]
        else:
            missing.append(f"{component.get('name')} {component.get('version')}")
    Path(path).write_text(json.dumps(document, indent=2), encoding="utf-8")
    if missing:
        print(f"::warning::SBOM has no license for {len(missing)}: {', '.join(missing)}")


if __name__ == "__main__":
    if len(sys.argv) != 2:  # noqa: PLR2004
        sys.exit("usage: licenses.py <sbom.cdx.json>")
    fill(sys.argv[1])
