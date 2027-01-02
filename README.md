# Browser Remote Desktop for Wayland Linux

More self-hosted builds that replace paid subscriptions, plus my exact stack: [expatrocious.github.io](https://expatrocious.github.io)

Control your real Linux desktop from any browser, including Safari on an iPhone, with no app to install and no account to sign up for. It runs on your own computer and stays private on your own network.

One small program written in Rust: 9 MB, nothing beside it. It was made for [Omarchy](https://omarchy.org) (Hyprland).

## Why it exists

The usual tools don't cover a modern Linux desktop:

- **Chrome Remote Desktop** on Linux supports X11 only, so it can't show an existing Wayland session like Hyprland. It also needs a Google account.
- **Parsec** can't host on Linux at all ([Parsec's own help page](https://support.parsec.app/hc/en-us/articles/32381494397332-Parsec-App-for-Linux)).

## What it does

- **Your real desktop, live, as video** made by the graphics chip: light while things move, and sharp to the last pixel a moment after they stop. Where video isn't possible, plain pictures take over by themselves.
- **Made for fingers.** Like a trackpad or like a phone, as you prefer: swipe, tap, hold to drag, scroll with momentum, pinch to zoom where your fingers are. Three fingers up open the keyboard, three sideways go to the next workspace, four up show all windows.
- **What you scroll stays under your finger**, in every program. Each kind of program makes something else of the same movement, so it was measured for the common ones and is evened out.
- **The whole keyboard types:** currency signs, accented letters and Cyrillic from a phone; every shortcut from a real keyboard. On a Mac, ⌘ is the Super key. All shortcuts your desktop describes can be searched and tapped in the menu.
- **Copy and paste across both computers**, text and pictures. What a password manager copies is never shown.
- **Sound** from the computer, even while its speakers are muted.
- **The real pointer:** resize arrows at window edges, the text bar, the hand over links. It is drawn in your browser, so it moves without waiting for the line.
- **Files:** look through your home folder, send files there, and fetch them.
- **All windows at once**, like Mission Control on a Mac. Tap one and the phone zooms to it.
- **Face ID instead of the password**, or Touch ID, a fingerprint, Windows Hello: one tap after the first time. Each device gets a key of its own (a passkey).
- **Several monitors**, and zoom with a small map of the whole desktop.
- **It comes back by itself** after a dead spot, another network, a pause in your pocket, or a restart of the desktop.
- **Your desktop's colours** on Omarchy, on every screen of it.
- **Gone when you are:** while nobody looks it takes no pictures, no processor time and about 20 MB (5 before the first visit).

## How fast

A whole new page of small text on a 4K screen, over a line 75 ms away (there and back), from pressing the key to seeing it:

| Line | readable after | sharp to the last pixel after |
|---|---|---|
| 50 Mbit/s | 133 ms | 165 ms |
| 15 Mbit/s | 143 ms | 252 ms |

75 of these are the distance itself. Typing, moving and scrolling need far less than a whole page. Measured with `tests/speed.mjs` over a pretended line (`tests/line.sh`), with an AMD 780M.

## What it needs

- **A Wayland desktop that lets programs share the screen and type** (`ext-image-copy-capture`, `wlr-virtual-pointer`, `virtual-keyboard`, `ext-data-control`). It is tested on Hyprland 0.57. Others that have these, such as Sway 1.11 or newer, should work but are not tested; workspaces, the list of shortcuts, evened out scrolling and the overview need Hyprland. GNOME and KDE don't offer them.
- **A graphics chip with OpenGL 4.5**, and for video one whose driver makes H.264 through VA-API (AMD and Intel do; NVIDIA's own driver doesn't, so you get plain pictures).
- systemd, and to build it Rust 1.88 or newer and a C compiler.
- For the rest, if you want it: PipeWire or PulseAudio and Opus for sound, [Quickshell](https://quickshell.org) (`qs`) for all windows at once, [Tailscale](https://tailscale.com) to reach it from your phone.

Arch or Omarchy:

```bash
sudo pacman -S --needed rust base-devel libva libpulse opus
```

## Install

```bash
git clone https://github.com/Expatrocious/browser-remote-desktop.git
cd browser-remote-desktop
./install.sh
```

It builds the program, puts it into `~/.local/bin`, starts it as a service of your own (`remote-desktop.service`), makes a password (in `~/.config/remote-desktop/initial-password.txt`) and tells what works on your computer and what is missing. Then let your other devices in:

```bash
remote-desktop publish private
```

Open the `https://` address it prints on your phone and sign in. On an iPhone, use Share > Add to Home Screen for the whole screen.

**To update**, `git pull` and run `./install.sh` again. If the new version doesn't answer, the one before comes back by itself; `./install.sh --back` does that whenever you like. Your password stays. Version 1 (several programs in Python, with wayvnc and noVNC) is replaced the same way.

## Commands

| Command | What it does |
|---|---|
| `remote-desktop check` | Goes through every part and says what is missing |
| `remote-desktop status` | Who is connected, how far away, over which line |
| `remote-desktop password` | Choose another password; everybody has to sign in again |
| `remote-desktop publish private` | Only devices signed in to your Tailscale can reach it |
| `remote-desktop publish public` | Anyone with the link can reach the password page (Tailscale Funnel) |
| `remote-desktop publish off` / `status` | Nobody but this computer / show the address |
| `remote-desktop click X Y`, `key ctrl+l`, `type TEXT`, … | For scripts on this computer: `remote-desktop help` lists them |

The service also answers `wayvncctl` at `$XDG_RUNTIME_DIR/remote-desktop/wayvnc-ctl.sock` (`client-list`, `output-list`, `output-set` and a few more), so scripts made for wayvnc go on working.

## How it works

```
phone browser ──HTTPS, WebSocket──> tailscale serve ──> remote-desktop (127.0.0.1:6080) ──> your Wayland desktop
       └───────direct line: WebTransport over UDP───────────────┘
```

- **The screen** (`src/screen`): the window manager copies what changed into the chip's memory. A small program on the chip compares it, tile by tile, with what each browser has, and looks whether something only moved. Then a plan decides how fine every part may be so that the picture is there in time: new things first, coarser if they have to be, sharpened as soon as the line is free. The encoder is fed with that plan region by region, directly through VA-API.
- **The line** (`src/serve/line.rs`, `talk.rs`): the program knows how much the line to each browser carries and never has more on its way than that, so nothing queues up. The page starts over the ordinary way through `tailscale serve` and changes over, in the middle of the conversation, to a direct one (WebTransport) when there is one: a lost packet holds up nothing else there, and it doesn't start slowly after every pause. It needs HTTPS certificates switched on in Tailscale, and `sudo tailscale set --operator=$USER` once.
- **The hands** (`src/input`): pointer and keys go in through the same doors as a real mouse and keyboard. Momentum runs on the computer, so it is even on any line. Keys are let go when a phone goes silent, and pressed again when it speaks.
- **The page** (`page`): plain JavaScript without any library, 156 KB, built into the program and sent as one answer. A browser can only be spoken to in its own language; everything else is Rust.
- It starts with your login, before the desktop does, waits for it, and finds the next one by itself. If a vital part ever breaks, the whole program ends and is back within a second, and the pages connect again.

**Your own helpers**, if your desktop has them:

- `~/.config/remote-desktop/overview`: a program that shows all windows at once. It is called with `open`, `close` or `state`, and `state` prints `open` or `closed`. Without one, `overview/shell.qml` does it with Quickshell.
- `~/.local/bin/privacy-mode`: a program that covers the monitors while you work from elsewhere (`on`, `off`, `keep`). The menu then has a switch for it.

Another port: `systemctl --user edit remote-desktop` and add `Environment=RD_PORT=6090` under `[Service]`.

## Security

- It listens on 127.0.0.1 only. Nothing is reachable from the network until you publish it.
- The direct line is open on your Tailscale addresses only (UDP 6081), with Tailscale's certificate, and lets in nobody but a page that is signed in already: each gets a ticket that works once.
- With `publish private`, only devices on your tailnet can open the page. With `public`, anyone can reach the password page: use a strong password, or stay private.
- The password is kept as a scrypt hash. After five wrong tries nobody can try another one for 15 minutes. Sessions last 12 hours, or 30 days if you choose to stay signed in, and end when the password changes.
- For Face ID and the like the computer keeps nothing but the public half of a key: what lies on its disk opens nothing. The key works for your address only, after the device has recognized you, and every answer counts once. Remove a lost device in the menu (`Sign in with …`): that signs it out at once, and every browser that came in with the password alone, as that could be the same device. A new password throws everybody out.
- Whoever signs in controls your desktop and can read and write the files in your home folder. Treat the password like your computer's password.

## Tests

```bash
cargo test --lib          # the parts for themselves
tests/run.sh              # everything, with real browsers on a second desktop
```

`tests/run.sh` needs `chromium`, `node` and a second, invisible desktop to play with, so that it never touches yours: `RD_LAB` names a command that runs programs there (`run`, `bg`), presses its keys (`keys`), moves its mouse (`mouse`), asks its window manager (`ctl`) and takes its picture (`shot`). `tests/install.sh` tries the installer in a home folder of its own. Where WebKitGTK is installed, the page is also tried in Safari's engine.

## Uninstall

```bash
remote-desktop publish off   # if you published it
./uninstall.sh               # --purge removes the password, too
```

## License

MIT, see [LICENSE](LICENSE). What it is built with: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Built with AI: Claude wrote the code, and it was designed and tested on a real Omarchy desktop.
