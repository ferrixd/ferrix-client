# Ferrix

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
  <img src="docs/brand/logo-light.svg" alt="The logo of Ferrix" height="96">
</picture>

**IRC, at home on your device.**

A native IRC client, made for [ferrixd](https://github.com/ferrixd/ferrixd) and
useful with any other server. The core is written in Rust, the interface in
Qt Quick. There is no browser inside, no telemetry, and no service in between:
Ferrix talks only to the servers you enter.

![A channel in Ferrix](docs/pictures/chat.png)

> [!NOTE]
> Version 1.0.0 is being prepared, see [what is new](CHANGELOG.md). Until it is
> [released](https://github.com/ferrixd/ferrix-client/releases), CI makes
> [packages](docs/packaging/README.md) to try out.

## What works

- Several networks, with login by SCRAM-SHA-256 or PLAIN
- TLS 1.3 with post-quantum key exchange where the server has it, and a clear
  question when a certificate cannot be verified
- Messages of one or several lines, replies, reactions, deleting, typing
  notices, and a reading position shared between devices
- Loading what you missed, and older messages as you scroll
- End-to-end encrypted messages, with keys to compare and devices to approve,
  together with the web client of ferrixd
- Accounts and login with a passkey or a password, as you like: passkeys on this
  device, on security keys and, on Windows, in the system. Also client
  certificates and tokens of a central login
- SOCKS5 proxies and Tor, for everything or for single networks
- A lock with a passphrase, also by itself after some time; a strict mode for
  privacy; encrypted backups, and export of messages and networks
- Files, pictures, videos and voice messages, encrypted before the upload, and
  without the hidden details of a photo; a gallery for each conversation
- Quoting and forwarding, all emoji, colors for code
- Invitations to a channel, also as a QR code
- Calls with sound, camera and shared screens, between two people and in channels,
  also with a key to hold for talking
- Profiles, moderation, ignoring people, and the commands of bots
- Administration for those who run a ferrixd server: people, bans, accounts,
  channels, links, events, restart; only what their role allows
- Notifications of the system, with quiet hours
- IRC over WebSocket, and a check that says why a connection fails
- An encrypted database on the device, and search in it without a connection,
  with operators such as `from:`, `server:`, `has:image`, `is:mention`, `before:`
- Writing without a connection: messages wait, also over a new start of Ferrix
- Favorites, folders, an archive, and silent conversations
- An inbox for all networks, with mentions, bookmarks and reminders
- `irc://` and `ircs://` links, an icon in the tray, staying in the background,
  and starting with the computer
- Dark, light, black and high-contrast themes; a modern, a compact and a
  classic layout; own colors; narrow windows
- Everything works with the keyboard, and the shortcuts can be changed
- On Android: made for one hand, with pushes that only your phone can read
- German and English

[docs/compatibility](docs/compatibility/README.md) has the exact state of every
feature, and says what is tested.

| Dark, with the members | On a phone |
| ---------------------- | ---------- |
| ![The dark theme](docs/pictures/dark.png) | ![A channel on a phone](docs/pictures/phone.png) |

| Platform | State |
| -------- | ----- |
| Linux | Built, tested and packaged in CI, and tried by hand. Wayland is the standard; X11 is there for desktops without it |
| Windows, macOS | Built, tested and packaged in CI, where the window opens; nobody has tried it by hand yet |
| FreeBSD | The same, but calls have no camera and no screen of one's own |
| Android | Built, and started in an emulator in CI; nobody has tried it on a phone yet. Android 10 or later |
| iOS | Built and started in a simulator in CI only. Without pushes, and without a camera in calls |

## Building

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

## More

- [Architecture](docs/architecture/README.md)
- [Security and privacy](docs/security/README.md)
- [Packages](docs/packaging/README.md)
- [Development](docs/development/README.md)
- [Compatibility](docs/compatibility/README.md)

## License

Ferrix is under the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), whichever you prefer. What you contribute
is under both as well. [Parts made by others](docs/development/README.md#license),
such as Qt, have licenses of their own.
