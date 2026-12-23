# 0056: CNDT projects in Finder

## Context

macOS did not know what a `.cndt` file was. The file already holds a picture
of the part (decision 0025).

## Decision

- `apps/desktop/Info.plist` declares the type `io.github.zitlem.cndt.project`
  and that CNDT edits it. It does not conform to `public.zip-archive`, so
  Finder does not offer to unpack it.
- Opening such a file starts or uses CNDT. Unsaved work is asked about first.
- A Quick Look thumbnail extension (`apps/desktop/macos`, Swift, system
  frameworks only) draws the saved picture. It reads the zip entry itself and
  never opens the model.
- `apps/desktop/macos/install.sh` builds, signs for the local Mac and installs.

## Consequences

- The extension is not in the release installers: signing for other Macs is
  not set up.
- A project with no solid has no picture and shows the CNDT icon.
