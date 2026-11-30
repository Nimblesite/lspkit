"""License gate, third-party notices and SBOM licenses for lspkit's releases.

[REL-LICENSES] Two subcommands:

- notices <tools-dir> <out-file>: reads every .NET engine build's deps.json
  under <tools-dir>, checks each NuGet library it ships against the same
  permissive allow-list cargo-deny enforces (deny.toml), and writes
  THIRD-PARTY-NOTICES.md with each library's license, copyright and its own
  license and notice files. An unlisted, missing or file-based license fails.
- sbom <sbom.cdx.json>: fills the license of every Rust crate (from
  `cargo metadata`) and NuGet package (from its restored nuspec) that syft's
  CycloneDX SBOM leaves blank, and reports any it cannot fill.

Usage: python3 scripts/licenses.py notices <tools-dir> <out-file>
       python3 scripts/licenses.py sbom <sbom.cdx.json>
"""

import json
import os
import subprocess
import sys
from pathlib import Path
from xml.etree import ElementTree

# lspkit's own .NET projects carry the repository's license.
OWN_LICENSE = "MIT"
REPO = Path(__file__).resolve().parent.parent
ALLOWED = frozenset({"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause"})
# A package's own license text, and the notices its license requires shipping
# with it (Apache-2.0 section 4d: NOTICE).
LICENSE_FILES = frozenset({"license", "license.txt", "license.md"})
NOTICE_ONLY_FILES = frozenset({"notice", "notice.txt", "notice.md", "third-party-notices.txt"})
MIT_TEXT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""


def shipped_libraries(tools: Path) -> list[tuple[str, str]]:
    """List every NuGet library (id, version) any engine build ships."""
    libraries = set()
    for deps in sorted(tools.glob("*/*.deps.json")):
        entries = json.loads(deps.read_text(encoding="utf-8"))["libraries"]
        libraries.update(
            tuple(key.split("/", 1)) for key, value in entries.items() if value["type"] == "package"
        )
    if not libraries:
        sys.exit(f"licenses: no NuGet libraries found under {tools}")
    return sorted(libraries)


def package_dir(name: str, version: str) -> Path:
    """Find the restored package folder in the NuGet global packages folder."""
    root = os.environ.get("NUGET_PACKAGES") or Path.home() / ".nuget" / "packages"
    return Path(root) / name.lower() / version.lower()


def local_tag(element: ElementTree.Element) -> str:
    """Return an element's tag without its XML namespace."""
    return element.tag.rsplit("}", 1)[-1]


def metadata(folder: Path, name: str) -> dict[str, ElementTree.Element]:
    """Read the nuspec's metadata children, keyed by local tag name."""
    nuspec = ElementTree.parse(folder / f"{name.lower()}.nuspec").getroot()
    found = next(child for child in nuspec if local_tag(child) == "metadata")
    return {local_tag(child): child for child in found}


def license_of(name: str, meta: dict[str, ElementTree.Element]) -> str:
    """Return the library's SPDX license expression, failing unless it is allowed."""
    element = meta.get("license")
    if element is None or element.get("type") != "expression":
        sys.exit(f"licenses: {name} declares no SPDX license expression")
    expression = (element.text or "").strip()
    if expression not in ALLOWED:
        sys.exit(f"licenses: {name} is {expression}, not in {sorted(ALLOWED)}")
    return expression


def notice_texts(folder: Path, expression: str, copyright_line: str) -> list[str]:
    """Return the package's own license and notice files, or the MIT text it grants."""
    wanted = LICENSE_FILES | NOTICE_ONLY_FILES
    files = sorted(path for path in folder.iterdir() if path.name.lower() in wanted)
    texts = [path.read_text(encoding="utf-8", errors="replace").strip() for path in files]
    if not any(path.name.lower() in LICENSE_FILES for path in files):
        if expression != "MIT":
            sys.exit(f"licenses: {folder.name} ships no {expression} license text")
        texts.insert(0, f"{copyright_line}\n\n{MIT_TEXT}".strip())
    return texts


def section(name: str, version: str, seen: dict[str, str]) -> str:
    """Write one library's notices; a text an earlier library carried is only referenced."""
    folder = package_dir(name, version)
    meta = metadata(folder, name)
    expression = license_of(name, meta)
    copyright_line = (meta["copyright"].text or "").strip() if "copyright" in meta else ""
    blocks = []
    for text in notice_texts(folder, expression, copyright_line):
        first = seen.setdefault(text, name)
        blocks.append(
            f"```text\n{text}\n```" if first == name else f"The same notices as {first}, above."
        )
    return (
        f"## {name} {version}\n\nLicense: {expression}. {copyright_line}\n\n"
        + "\n\n".join(blocks)
        + "\n"
    )


def notices(tools: str, out: str) -> None:
    """Gate every shipped library's license and write the notices file."""
    seen: dict[str, str] = {}
    sections = [section(name, version, seen) for name, version in shipped_libraries(Path(tools))]
    header = (
        "# Third-party notices\n\nNimblesite.LspProfiler.DotNet.Engine ships these libraries "
        "in every tools/<rid>/ build. Their licenses and notices follow.\n\n"
    )
    Path(out).write_text(header + "\n".join(sections), encoding="utf-8")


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


def nuget_license(name: str, version: str) -> str | None:
    """Return a restored NuGet package's SPDX expression, if it is restored and has one."""
    folder = package_dir(name, version)
    if not (folder / f"{name.lower()}.nuspec").is_file():
        return None
    element = metadata(folder, name).get("license")
    if element is None or element.get("type") != "expression":
        return None
    return (element.text or "").strip()


def own_projects() -> frozenset[str]:
    """Name every .NET assembly this repository builds (AssemblyName, else the file stem)."""
    names = set()
    for project in [*REPO.glob("dotnet/**/*.csproj"), *REPO.glob("dotnet/**/*.fsproj")]:
        root = ElementTree.parse(project).getroot()
        assembly = next((e.text for e in root.iter() if local_tag(e) == "AssemblyName"), None)
        names.add((assembly or project.stem).strip())
    return frozenset(names)


def component_type(component: dict) -> str:
    """Return syft's package type for one SBOM component."""
    properties = component.get("properties", [])
    return next((p["value"] for p in properties if p["name"] == "syft:package:type"), "")


def license_for(
    component: dict, crates: dict[tuple[str, str], str], own: frozenset[str]
) -> str | None:
    """Return the license a blank Rust or NuGet component should carry."""
    key = (component.get("name", ""), component.get("version", ""))
    kind = component_type(component)
    if kind == "rust-crate":
        return crates.get(key)
    if kind == "dotnet":
        return OWN_LICENSE if key[0] in own else nuget_license(*key)
    return None


def sbom(path: str) -> None:
    """Fill blank Rust and NuGet licenses in a CycloneDX SBOM in place."""
    document = json.loads(Path(path).read_text(encoding="utf-8"))
    crates = crate_licenses()
    own = own_projects()
    missing = []
    for component in document.get("components", []):
        if component.get("licenses") or component_type(component) not in {"rust-crate", "dotnet"}:
            continue
        expression = license_for(component, crates, own)
        if expression:
            component["licenses"] = [{"expression": expression}]
        else:
            missing.append(f"{component.get('name')} {component.get('version')}")
    Path(path).write_text(json.dumps(document, indent=2), encoding="utf-8")
    if missing:
        print(f"::warning::SBOM has no license for {len(missing)}: {', '.join(missing)}")


COMMANDS = {"notices": (notices, 2), "sbom": (sbom, 1)}

if __name__ == "__main__":
    command = COMMANDS.get(sys.argv[1] if len(sys.argv) > 1 else "")
    if command is None or len(sys.argv) != command[1] + 2:
        sys.exit("usage: licenses.py notices <tools-dir> <out-file> | sbom <sbom.cdx.json>")
    command[0](*sys.argv[2:])
