# Packages

Each package is made on the system that it is for:

| Command | What it makes | What it needs |
| ------- | ------------- | ------------- |
| `cargo xtask package deb` | `.deb` for the Debian or Ubuntu it is made on | dpkg |
| `cargo xtask package rpm` | `.rpm` for the Fedora it is made on | rpmbuild |
| `cargo xtask package appimage` | An AppImage with Qt inside, for systems that are not older than the one it is made on (in CI: Ubuntu 24.04 with glibc 2.39) | `LINUXDEPLOY` names [linuxdeploy](https://github.com/linuxdeploy/linuxdeploy), with its Qt plugin next to it |
| `cargo xtask package windows` | A ZIP that runs from any directory, an installer, and an MSI for many computers | Visual Studio; Inno Setup 6 for the installer, WiX 5 for the MSI |
| `cargo xtask package macos` | A disk image | The tools of Xcode |
| `cargo xtask package freebsd` | A `.pkg` | pkg |
| `cargo xtask package port` | The [port](../../packaging/freebsd) for FreeBSD with its list of crates; nobody has built it in the tree of ports yet | |
| `cargo xtask package android` | An APK, and a bundle for stores | See [Android and iOS](../development/phones.md) |
| `cargo xtask package ios` | An app without a signature | The same |

They end up in `target/packages`, each with a list of its parts in the format
of CycloneDX (`.cdx.json`). The Flatpak is made from its
[manifest](../../packaging/linux/chat.ferrix.Ferrix.yml).

The workflow [Packages](../../.github/workflows/packages.yml) makes all of them,
installs them on a fresh system and starts them. It runs for tags, by hand, and
for pull requests that touch the packages. What it makes stays with the run, and
for a tag it is also put into the draft of a [release](#a-release).

CI makes the `.deb` and the AppImage for x86-64 and for ARM, and a list of
checksums for everything. For a tag such as `v1.0.0` it also says, signed by
GitHub, which commit and which run a package is from:

```sh
gh attestation verify <package> --repo ferrixd/ferrix-client
```

## A release

1. Set the version in `Cargo.toml`. Describe it in `CHANGELOG.md`, and add it to
   `packaging/linux/chat.ferrix.Ferrix.metainfo.xml`. `cargo xtask check` says
   if one of them is missing.
2. Write the day into both: `## 1.0.0 (2027-01-31)` and `date="2027-01-31"`.
   `cargo xtask release v1.0.0` says if anything is missing, and shows what the
   release will say.
3. Put the tag `v1.0.0` on that commit of `main` and push it. The workflow makes
   all packages and a **draft** with them, the checksums and the changes. It
   stops at once if something from the step before is missing.
4. Look at the draft, try some packages, and publish it by hand. From then on,
   Ferrix tells those who want to know that there is a newer version.

For Android, a release needs a key that stays the same for good: Android takes a
new version only with the key of the old one. Make it once, keep a copy in a safe
place, and give it to the workflow as the secrets `ANDROID_KEYSTORE` (the file
in Base64), `ANDROID_KEYSTORE_ALIAS` and `ANDROID_KEYSTORE_PASSWORD`. Without
them, a tag stops at once, as an app with a key for tests could never be updated.

```sh
keytool -genkeypair -keystore ferrix.keystore -alias ferrix -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 ferrix.keystore
```

### Komi Store

[Komi Store](https://github.com/komi-store/komi-store) installs what projects
release on GitHub: for Android, Windows, macOS and Linux. Nothing has to be sent
there. It finds Ferrix by itself once a release is published that

- is neither a draft nor a pre-release,
- has files to install: our APK, EXE, MSI, DMG, DEB, RPM and AppImage,
- has an APK with the same key as the one before, or updates fail.

Topics of the repository, such as `android`, `linux`, `windows`, `macos`, `irc`
and `chat`, help people to find it.

## Not there yet

- **Nothing is signed** for Windows and macOS. That takes certificates of Apple and of Microsoft.
  Until then, macOS refuses the app at first (System Settings, Privacy &
  Security, *Open Anyway*), and Windows warns about the installer.
- MSIX, packages for Windows on ARM, RPM and Flatpak for ARM, and entries in
  Flathub or other stores.
- Ferrix only says that there is a newer version, if the person wants that. It
  does not install it.

## What belongs to a package

- The two licenses of Ferrix are in every package. Those of all parts are in `THIRD-PARTY.txt`, made from the sources of
  the crates. Packages with Qt inside also have the texts of the LGPL and say
  where its source is.
- Qt is linked dynamically, except on iOS, where it only comes as a static
  library.
- The name for desktops and systems is `chat.ferrix.Ferrix`.
- The program is called `ferrix` there, and `ferrix-app` in the build.
