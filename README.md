<!-- markdownlint-disable MD033 MD041 -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" alt="Ferrix" height="110">
</picture>

**IRC, at home on your device**

A native IRC client for the desktop and the phone, made for
[ferrixd](https://github.com/ferrixd/ferrixd)<br>
and useful with any other server.

[![CI](https://github.com/ferrixd/ferrix-client/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ferrixd/ferrix-client/actions/workflows/ci.yml)
![Rust and Qt Quick](https://img.shields.io/badge/Rust-Qt_Quick-d4581e?logo=rust&logoColor=white)
[![License: MIT or Apache 2.0](https://img.shields.io/badge/license-MIT_%2F_Apache--2.0-1b1815)](#license)

[**Get Ferrix**](#get-ferrix) ·
[What it can do](#what-it-can-do) ·
[What is new](CHANGELOG.md) ·
[Build it](#building-it-yourself) ·
[Documentation](#documentation)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/hero-dark.png">
  <img src="docs/pictures/hero-light.png" alt="A channel in Ferrix in a window, and the conversations on a phone" width="900">
</picture>

</div>

## Why Ferrix

- **Really native.** The core is written in Rust, the interface in Qt Quick.
  There is no browser inside.
- **Nobody in between.** No telemetry, no account with us, no service of ours:
  Ferrix talks only to the servers you enter.
- **Private by design.** Messages, files and calls can be encrypted from one end
  to the other, and the database on your device is encrypted.
  [What that covers, and what it does not](docs/security/README.md).
- **IRC as it can be today.** Replies, reactions, files, voice messages and calls
  where the server has them, and plain IRC everywhere else.

## Get Ferrix

The packages are at the
[releases](https://github.com/ferrixd/ferrix-client/releases), with checksums.
[How to check where they come from](docs/packaging/README.md).

| System | Packages | State |
| ------ | -------- | ----- |
| **Linux** | DEB, RPM, AppImage, Flatpak | Tested in CI and by hand. Made for Wayland; X11 works, too |
| **Windows** | Installer, MSI, ZIP | Tested in CI; nobody has tried it by hand yet |
| **macOS** | DMG, for Apple and Intel | Tested in CI; nobody has tried it by hand yet |
| **FreeBSD** | Package, port | The same; calls have no camera and no screen of one's own |
| **Android** 10 or later | APK; `arm64-v8a` is the one for phones | Started in an emulator; nobody has tried it on a phone yet |
| **iOS** | To build yourself | Started in a simulator. No pushes, and no camera in calls |

[Komi Store](https://github.com/komi-store/komi-store) can install them from
there, on Android as on the desktop.

## What it can do

**Talking**

- Replies, quotes, reactions, all emoji, forwarding, and Markdown with colored code
- Files, pictures, videos and voice messages, with a gallery for each
  conversation; hidden details such as the place are taken out of photos
- Calls with sound, camera and shared screens, between two people and in channels
- Write without a connection: messages wait, and what you missed is loaded later

**Keeping track**

- Several networks, and one inbox for all with mentions, bookmarks and reminders
- Search on the device, with filters such as `from:`, `has:image` or `before:`
- Favorites, folders, an archive, silent conversations and quiet hours

**Security and privacy**

- End-to-end encryption together with the web client of ferrixd, with keys to
  compare and devices to approve
- TLS 1.3, with post-quantum key exchange where the server has it
- Login with a passkey, a password, a client certificate or a central login
- An encrypted database, a lock with a passphrase, and encrypted backups
- Tor and SOCKS5, for everything or for single networks, and a strict mode

**Made to fit you**

- Light, dark, black and high contrast, with colors of your own; a modern, a
  compact and a classic layout
- Everything works with the keyboard, and the shortcuts can be changed
- On a phone it is made for one hand, and only your phone can read its pushes
- English and German

**For those who look after a channel or a server**

- Moderation, settings of channels, invitations as a link or QR code, and bots
- The administration of ferrixd: people, accounts, bans, links and events

[Every feature with its exact state](docs/compatibility/README.md)

## Building it yourself

You need a stable Rust, a C and C++ compiler, Perl and make. The app also needs
Qt 6.4 or later. On Debian 13 or Ubuntu 24.04:

```sh
sudo apt install build-essential perl cmake libgl-dev libasound2-dev qt6-base-dev qt6-declarative-dev qt6-l10n-tools \
  libudev-dev libvpx-dev libclang-dev libpipewire-0.3-dev libspa-0.2-dev libxcb1-dev libxcb-randr0-dev libxcb-shm0-dev libwayland-dev qt6-wayland \
  qml6-module-qtqml-workerscript qml6-module-qtquick qml6-module-qtquick-controls \
  qml6-module-qtquick-layouts qml6-module-qtquick-shapes qml6-module-qtquick-templates \
  qml6-module-qtquick-window qml6-module-qtquick-dialogs qml6-module-qt-labs-folderlistmodel qml6-module-qt-labs-platform fonts-noto-color-emoji
```

Videos also want `qml6-module-qtmultimedia`, and on Ubuntu 24.04 the packages
`gstreamer1.0-plugins-good` and `gstreamer1.0-libav`. Without them, they can be
saved.

```sh
cargo xtask doctor   # says what is missing
cargo xtask run      # builds and starts the app
```

To try it with a server of your own, run `cargo run -p ferrixd -- run --dev` in
a checkout of ferrixd and add the network `localhost` with port 6697.

There is also a small client for the command line, which needs no Qt:

```sh
cargo run -p ferrix-cli -- --help
```

## Documentation

| | |
| --- | --- |
| [Security and privacy](docs/security/README.md) | What Ferrix protects, and what it does not |
| [Compatibility](docs/compatibility/README.md) | Every feature, and how it is tested |
| [Packages](docs/packaging/README.md) | What there is to install, and how a release is made |
| [Architecture](docs/architecture/README.md) | How Ferrix is built |
| [Development](docs/development/README.md) | How to work on it |
| [Brand](docs/brand/README.md) | The logo, colors and words |

Something does not work? [Tell us](https://github.com/ferrixd/ferrix-client/issues).
For security problems, please see [SECURITY.md](SECURITY.md) first. Help is
welcome: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Ferrix is under the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), whichever you prefer. What you contribute
is under both as well. [Parts made by others](docs/development/README.md#license),
such as Qt, have licenses of their own.
