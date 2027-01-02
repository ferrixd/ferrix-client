# Android and iOS

Both use the same interface as the desktop. In a narrow window with a touch
screen it shows one thing at a time, with the main views at the lower edge. To
see that on a desktop:

```sh
FERRIX_TOUCH=1 cargo xtask run -- --data /tmp/ferrix-try
```

## How it fits together

Rust makes one library of the app for each processor. The tools of Qt put it
into an app, with [CMakeLists.txt](../../packaging/mobile/CMakeLists.txt).

On Android, most of the system can only be reached from Java:

- `packaging/mobile/android/src` has the Java: notifications with an answer,
  pushes, calls in the background, the camera, the screen, sharing, the key
  store, and unlocking with a finger or the face.
- `crates/ferrix-android` is the way there and back. `ask("name", json)` calls
  the method `Ferrix.ask` in Java; what Java says comes to `listen`.
- `crates/ferrix-push` is a library of its own, so that a push can be read
  without starting the rest.

## Android

This needs, apart from Rust, CMake, Ninja and nasm:

| | |
| - | - |
| Java 17 or later | |
| `ANDROID_HOME` | The SDK with `platforms;android-36`, `build-tools;35.0.0` and `ndk;27.2.12479018` |
| `FERRIX_QT` | The directory of one version of Qt, such as `~/Qt/6.11.3`, with `android_arm64_v8a`, `android_x86_64` and the kit of this computer, all with Qt Multimedia |
| `rustup target add` | `aarch64-linux-android x86_64-linux-android` |

```sh
cargo xtask build --platform android
adb install target/packages/ferrix-*-android-debug.apk
```

`FERRIX_ABIS=x86_64` builds only for the emulator. libvpx is downloaded and
built once; `FERRIX_VPX` names a directory that has it already.

`cargo xtask package android` makes an app for others, and a bundle for stores.
With `QT_ANDROID_KEYSTORE_PATH`, `QT_ANDROID_KEYSTORE_ALIAS`,
`QT_ANDROID_KEYSTORE_STORE_PASS` and `QT_ANDROID_KEYSTORE_KEY_PASS` it is
signed. Without them, the file ends with `-test.apk` and has a key that is
thrown away: the next one cannot be installed over it.

What the app writes into its log: `adb logcat -s Ferrix`.

## iOS

This needs a Mac with Xcode, and `FERRIX_QT` with the kits `ios` and `macos`.

```sh
rustup target add aarch64-apple-ios x86_64-apple-ios
cargo xtask build --platform ios      # for the simulator
cargo xtask package ios               # for devices, without a signature
```

What only Apple can allow is missing: a signature, pushes (APNs) and the
telephone of the system for calls (CallKit). All of it takes an account for
developers.
