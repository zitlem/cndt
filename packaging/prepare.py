#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Gathers what an installer must carry besides the program (TODO D10).

Run after a release build, with PREFIX the conda environment OpenCascade came
from. Writes apps/desktop/tauri.release.conf.json, which `tauri build
--config` lays over the normal configuration, and the licence list.
"""

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "packaging"
CONFIG = ROOT / "apps" / "desktop" / "tauri.release.conf.json"


def mac_libraries(binary, lib):
    """Every library under `lib` the binary needs, directly or not."""
    found, todo = {}, [binary]
    while todo:
        listing = subprocess.run(
            ["otool", "-L", str(todo.pop())], check=True, capture_output=True, text=True
        ).stdout
        for line in listing.splitlines()[1:]:
            name = line.strip().split(" (")[0]
            if name.startswith("@rpath/"):
                path = lib / name[len("@rpath/") :]
            elif name.startswith(str(lib)):
                path = pathlib.Path(name)
            else:
                continue
            if not path.exists():
                sys.exit(f"{name} is needed but is not in {lib}")
            if path.name not in found:
                found[path.name] = path
                todo.append(path)
    return [str(found[name]) for name in sorted(found)]


def linux_libraries(binary, lib, into):
    """Copies into `into` what the binary needs from `lib`, and nothing else.

    The environment also holds desktop libraries. Had linuxdeploy the whole
    of it to search, it would take those in place of the system's, and they
    do not fit together with the system's GTK.
    """
    into.mkdir(exist_ok=True)
    seen, todo = set(), [binary]
    while todo:
        listing = subprocess.run(
            ["readelf", "-d", str(todo.pop())], check=True, capture_output=True, text=True
        ).stdout
        for name in re.findall(r"\(NEEDED\).*\[(.+?)\]", listing):
            path = lib / name
            if name not in seen and path.exists():
                seen.add(name)
                shutil.copy2(path, into / name)
                todo.append(path)
    if not any(name.startswith("libTKernel") for name in seen):
        sys.exit(f"the program needs no OpenCascade library from {lib}")


def licences(prefix):
    """One line per conda package whose files may be in the installer."""
    lines = [
        "Third-party libraries shipped with CNDT",
        "",
        "OpenCascade Technology is used under the GNU LGPL 2.1 with the OCCT",
        "exception. Its source is at https://github.com/Open-Cascade-SAS/OCCT,",
        "and its libraries are separate files here that you may replace.",
        "",
        "Packages the libraries come from (name, version, licence, source):",
    ]
    for meta in sorted((prefix / "conda-meta").glob("*.json")):
        info = json.loads(meta.read_text(encoding="utf-8"))
        lines.append(
            f"- {info['name']} {info['version']}: {info.get('license', 'unknown')} ({info.get('url', '')})"
        )
    return "\n".join(lines) + "\n"


def main():
    prefix = pathlib.Path(os.environ["PREFIX_DIR"])
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "THIRD-PARTY.txt").write_text(licences(prefix), encoding="utf-8")
    resources = {
        "../../LICENSE": "LICENSE",
        "../../NOTICE": "NOTICE",
        "../../target/packaging/THIRD-PARTY.txt": "THIRD-PARTY.txt",
    }
    bundle = {"active": True, "resources": resources}
    if sys.platform == "darwin":
        binary = ROOT / "target" / "release" / "cndt-desktop"
        bundle["targets"] = ["app", "dmg"]
        bundle["macOS"] = {"frameworks": mac_libraries(binary, prefix / "lib")}
    elif sys.platform == "win32":
        # The environment holds OpenCascade and what it needs, nothing else.
        # Copied beside the build first: Tauri drops the drive letter of an
        # absolute path, and the environment is on another drive.
        copies = OUT / "dlls"
        copies.mkdir(exist_ok=True)
        for dll in sorted((prefix / "Library" / "bin").glob("*.dll")):
            shutil.copy2(dll, copies / dll.name)
            resources[f"../../target/packaging/dlls/{dll.name}"] = dll.name
        bundle["targets"] = ["nsis"]
    else:
        # linuxdeploy finds the libraries itself, through LD_LIBRARY_PATH.
        bundle["targets"] = ["appimage"]
        binary = ROOT / "target" / "release" / "cndt-desktop"
        libs = OUT / "libs"
        linux_libraries(binary, prefix / "lib", libs)
        # Look only there, not in the whole environment.
        subprocess.run(["patchelf", "--set-rpath", str(libs), str(binary)], check=True)
        # linuxdeploy leaves the C++ runtime to the system, but these
        # libraries are newer than the one an older system has. Its licence
        # (GPL with the GCC runtime exception) is in the list with the rest.
        bundle["linux"] = {
            "appimage": {
                "files": {
                    f"/usr/lib/{name}": str(prefix / "lib" / name)
                    for name in ("libstdc++.so.6", "libgcc_s.so.1")
                }
            }
        }
    CONFIG.write_text(json.dumps({"bundle": bundle}, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
