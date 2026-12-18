"""Add the bundled native code, which Cargo can't see, to the SBOM cargo-cyclonedx wrote.

Fails when native-components.cdx.json no longer matches what the build pins, so the
hand-kept list can't silently go stale after a crate or PDFium bump.
"""

import argparse
import json
import sys
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cargo-sbom", type=Path, required=True)
    parser.add_argument("--native", type=Path, required=True)
    parser.add_argument("--build-rs", type=Path, required=True)
    parser.add_argument("--version", default="")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    sbom = json.loads(args.cargo_sbom.read_text())
    native = json.loads(args.native.read_text())["components"]
    build_rs = args.build_rs.read_text()
    crates = {c.get("purl", "").split("?")[0] for c in sbom.get("components", [])}

    stale = []
    for component in native:
        pins = {p["name"]: p["value"] for p in component.get("properties", [])}
        crate = pins.get("files-cleaner:pinned-by-crate")
        line = pins.get("files-cleaner:pinned-by-build-rs")
        if crate and f"pkg:cargo/{crate}" not in crates:
            stale.append(f"{component['name']}: Cargo.lock no longer has {crate}")
        if line and line not in build_rs:
            stale.append(f"{component['name']}: build.rs no longer has {line}")
    if stale:
        for message in stale:
            print(f"::error file={args.native}::{message}; update {args.native.name}")
        sys.exit(1)

    sbom.setdefault("components", []).extend(native)
    if args.version:
        sbom["metadata"]["component"]["version"] = args.version.removeprefix("v")
    args.out.write_text(json.dumps(sbom, indent=2) + "\n")


if __name__ == "__main__":
    main()
