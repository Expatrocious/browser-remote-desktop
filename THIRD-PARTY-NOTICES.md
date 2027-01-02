# Third-party software

This repository contains only this project's own code, its own icons, and the page is made without any library. What is used from others:

**Built into the program** (Rust crates, fetched by Cargo; `Cargo.lock` names every version, and `cargo tree -e normal --format "{p} {l}"` lists them with their licenses). All are under permissive licenses (MIT, Apache-2.0, ISC, BSD-3-Clause, Zlib, Unicode-3.0). The ones it asks for itself:

- tokio, hyper, hyper-util, http-body-util, bytes (MIT): the server
- quinn, rustls, rcgen, web-transport-proto, ring (MIT, Apache-2.0, ISC): the direct line
- wayland-client and the wayland-protocols crates (MIT): talking to the desktop
- scrypt, flate2, png, serde, serde_json, anyhow, libc (MIT or Apache-2.0)

**Opened while it runs, if your system has them** (not included): libva (MIT), Mesa's libgbm and libEGL (MIT), libxkbcommon (MIT), libjpeg-turbo (BSD-style), PulseAudio's client library (LGPL-2.1-or-later), Opus (BSD-3-Clause).

**Separate programs it may call, if you have them** (not included): Tailscale, Quickshell, notify-send.

**Knowledge taken from others' sources:** which key codes Chromium accepts and gives a meaning (`src/input/keymap.rs`) comes from its tables `dom_code_data.inc` and `dom_us_layout_data.h` (The Chromium Authors, BSD-3-Clause).

Version 1 was built on [noVNC](https://github.com/novnc/noVNC), [wayvnc](https://github.com/any1/wayvnc) and [aiohttp](https://github.com/aio-libs/aiohttp). Thanks to their authors: it taught what this version needed to know.
