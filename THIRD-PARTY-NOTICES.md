# Third-party software

This repository contains only this project's own code. The following projects are used as
dependencies and are not included here:

- **noVNC** 1.6.0, https://github.com/novnc/noVNC, licensed under the Mozilla Public License 2.0.
  `install.sh` downloads the official release and verifies its SHA-256 checksum. The client in
  `client/` imports noVNC's modules (`core/rfb.js`, its keyboard helpers and `app/ui.js`) and does
  not modify noVNC's files.
- **wayvnc**, https://github.com/any1/wayvnc, licensed under the ISC license. Used as a separate
  program installed from your distribution.
- **aiohttp**, https://github.com/aio-libs/aiohttp, licensed under the Apache License 2.0. Used as
  a Python library installed from your distribution.
