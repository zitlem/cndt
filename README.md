# CNDT

Say it "sent it".

> Working name. Early development: it designs and programs a test part end to end, but nothing it produces has been proven on a machine yet. Do not run its G-code on a machine.

CNDT is an open-source CAD/CAM application for designing parts and machining them from the same model. The goal is a simple, single-window workflow with professional machining depth.

## Goals

- **One model.** Design a part, set up the job, generate toolpaths, simulate, and post G-code in one application. Toolpaths update when the design changes.
- **Simple first, deep when asked.** Each operation starts with a few fields and working defaults. Full control is always available.
- **Trustworthy output.** Simulation and verification before any G-code leaves the app.
- **Editable posts.** Every post-processor is a plain-text file a shop can read, change and share.
- **Many processes.** Milling first, then turning, 3D milling and wire EDM on the same core.
- **Cross-platform.** Windows, macOS and Linux. A web version is planned later.

## Status

**Nothing here has been run on a machine.** Every post and machine definition is unverified. "Built" means it has tests; much of the newest work has only been tried through the command line, not clicked in the app (see [docs/parity-report.md](docs/parity-report.md)).

| Area | Built | Not yet |
| --- | --- | --- |
| Design | Sketcher with constraints (lines, arcs, circles, ellipses, splines, text); extrude, cut, revolve, sweep, loft, holes, chamfer, fillet, shell, draft, rib, mirror, patterns, combine, direct edit; several bodies; parameters and work geometry; surface bodies; sheet metal with flat pattern to DXF; STEP and IGES in | Editing surfaces; flange on a flange |
| Assemblies and drawings | Placed components, rigid, revolute and slider joints, interference; drawing sheets with views, dimensions, notes and sections to PDF, DXF and SVG | Mates, linked part files, parts lists |
| Milling | 2.5D with compensation, leads and tabs; thread milling, rest, adaptive, trochoidal; 3D roughing and finishing patterns; engraving; probing; setups on sides, on a B table or at A/C angles; wrapping round a fourth axis; swarf and fixed-lean surfacing; feeds and speeds by material | Full simultaneous five-axis; tilted work plane codes |
| Turning | Face, rough, finish, groove, part, drill, thread; live drilling | Boring, constant surface speed, G71/G76 cycles |
| Wire EDM | Two-axis, taper and four-axis rough cuts | Skim passes, start holes |
| Posts | Fanuc, Haas, LinuxCNC, Mazak SmoothG, GRBL, Siemens, Mach3, Mach4; Fanuc and Haas A/C; Fanuc and Haas lathe; a generic wire post | Okuma, Heidenhain |
| Checks | Stock simulation and read-back of posted G-code; separate checks for lathe, wire, wrapped and five-axis work; linear static stress | Machine parts colliding; measured machine geometry |

Every editing feature is a command listed by `cndt commands`. The reasons are in the [decision records](docs/decisions/README.md).

## Building

You need:

- [Rust](https://rustup.rs). The exact version is pinned in `rust-toolchain.toml` and installs automatically.
- A C++ compiler (Xcode command-line tools, GCC or Clang, or Visual Studio).
- [Node.js](https://nodejs.org) 22 or later, for the desktop app's interface.
- On Linux, Tauri's system libraries: `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libxdo-dev libssl-dev`.
- [OpenCascade](https://dev.opencascade.org) 7.9.3, the geometry kernel:
  - macOS: `brew install opencascade`
  - Linux and Windows: `micromamba create -n occt -c conda-forge occt=7.9.3`, then set `OCCT_DIR` to that environment's folder.
  - On Linux, also set `RUSTFLAGS="-C link-arg=-Wl,-rpath,$OCCT_DIR/lib"` so programs find the libraries when they run.

```sh
cargo xtask ci                                     # build the interface and run every check CI runs
cargo run -p cndt-desktop                          # start the desktop app
cargo run -p cndt-cli -- info path/to/part.step    # show a STEP file's topology and size
```

The desktop app embeds the built interface, so after changing anything in `ui/`, rebuild it with `npm --prefix ui run build` (or run `cargo xtask ci`).

## Safety

CNC machines can cause serious injury and damage. Until a release is marked production-ready, nothing produced by this software should be run on a machine. Even then, always verify a program before running it. See [docs/safety.md](docs/safety.md).

This software comes with no warranty. See the license.

## Documentation

- [Architecture](docs/architecture.md)
- [Decision records](docs/decisions/README.md)
- [Safety gates](docs/safety.md)
- [Algorithm provenance](docs/provenance.md)
- [Contributing](CONTRIBUTING.md)

## License

CNDT is free software, licensed under the [GNU Affero General Public License, version 3 or later](LICENSE).

It is a public project and is meant to stay that way. Contributors keep their own copyright and there is no contributor license agreement, so no single person or company can relicense or close it.

What you make with CNDT is yours. G-code, part files, and the post-processors, machine definitions and tool libraries you write for your own shop are not covered by this license.

CNDT is an independent project. It is not affiliated with, endorsed by, or derived from any commercial CAD/CAM product.

## Installers

A `v*` tag builds a dmg (macOS), an NSIS installer (Windows) and an AppImage (Linux) with OpenCascade inside, kept as build artifacts. They are unsigned. The AppImage needs the system's graphics libraries (`libEGL`, `libGL`) and FUSE, which desktop distributions have.
