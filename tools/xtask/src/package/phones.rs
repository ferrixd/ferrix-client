//! Android and iOS. Rust makes one library for each processor, and the tools
//! of Qt an app of them; see `packaging/mobile/CMakeLists.txt`.
//!
//! - `FERRIX_QT` names the directory with the kits of one version of Qt, such
//!   as `~/Qt/6.11.3`. Besides those for the phones, that of this computer has
//!   to be there.
//! - `FERRIX_VPX` names one with libvpx for each processor. Otherwise it is
//!   built from its source.
//! - `FERRIX_ABIS` says for which processors to build, separated by commas.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{VERSION, absolute, at, copy, create, files, licenses, output, run, write};
use crate::target;

/// A kind of processor, as everybody calls it.
struct Arch {
    /// What Android and `FERRIX_ABIS` say.
    abi: &'static str,
    rust: &'static str,
    /// The kit of Qt.
    kit: &'static str,
    vpx: &'static str,
}

const ANDROID: &[Arch] = &[
    Arch {
        abi: "arm64-v8a",
        rust: "aarch64-linux-android",
        kit: "android_arm64_v8a",
        vpx: "arm64-android-gcc",
    },
    Arch { abi: "x86_64", rust: "x86_64-linux-android", kit: "android_x86_64", vpx: "x86_64-android-gcc" },
];

const DEVICE: Arch = Arch { abi: "arm64", rust: "aarch64-apple-ios", kit: "ios", vpx: "arm64-darwin-gcc" };
/// Qt has no kit for a simulator on the processors of Apple.
const SIMULATOR: Arch =
    Arch { abi: "x86_64", rust: "x86_64-apple-ios", kit: "ios", vpx: "x86_64-iphonesimulator-gcc" };

/// The oldest Android that Ferrix runs on. Also in `CMakeLists.txt`.
const SDK: u32 = 29;

fn place(name: &str, hint: &str) -> Result<PathBuf, String> {
    let dir = std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_dir());
    dir.ok_or_else(|| format!("{name} has to name {hint}"))
}

/// The kit of Qt for this computer, whose tools the others use.
fn host(qt: &Path) -> Result<PathBuf, String> {
    let kits = ["gcc_64", "gcc_arm64", "macos"].map(|kit| qt.join(kit));
    kits.into_iter()
        .find(|kit| kit.is_dir())
        .ok_or_else(|| format!("{} has no kit for this computer, such as gcc_64 or macos", qt.display()))
}

/// libvpx for a processor: where its `lib` and `include` are.
fn vpx(arch: &Arch, tools: &[(String, PathBuf)]) -> Result<PathBuf, String> {
    let all = std::env::var_os("FERRIX_VPX").map_or_else(|| target().join("mobile/vpx"), PathBuf::from);
    let dir = absolute(&all.join(arch.rust))?;
    if !dir.join("lib/libvpx.a").is_file() {
        let script = crate::root().join("packaging/mobile/libvpx.sh");
        run(Command::new("sh").arg(script).args([arch.vpx]).arg(&dir).envs(tools.iter().cloned()))?;
    }
    Ok(dir)
}

/// What works on pictures and sound.
const QUICK: [&str; 7] = ["ferrix-video", "sonora", "sonora-aec3", "sonora-fft", "str0m", "yuv", "zune-jpeg"];

fn cargo(arch: &Arch, release: bool, environment: &[(String, PathBuf)], args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["rustc", "--locked", "--target", arch.rust]);
    if release {
        command.arg("--release");
    }
    // What is in a library for debugging is larger than the rest of it.
    command.args(["--config", "profile.release.debug=0", "--config", "profile.dev.debug=0"]);
    // Whoever gets it with a phone pays for its size. Only what has to keep
    // up with a call is made for speed.
    command.args(["--config", "profile.release.lto=\"fat\"", "--config", "profile.release.opt-level=\"s\""]);
    for quick in QUICK {
        command.args(["--config", &format!("profile.release.package.{quick}.opt-level=3")]);
    }
    crate::run(command.args(args).envs(environment.iter().cloned()))
}

/// Where cargo puts a library.
fn made(arch: &Arch, release: bool, name: &str) -> PathBuf {
    target().join(arch.rust).join(if release { "release" } else { "debug" }).join(name)
}

/// What compilers for Android need to know.
fn ndk(arch: &Arch, sdk: &Path) -> Result<(PathBuf, Vec<(String, PathBuf)>), String> {
    let ndk = std::env::var_os("ANDROID_NDK_ROOT").map(PathBuf::from).filter(|dir| dir.is_dir());
    let newest = || {
        let mut all: Vec<_> =
            std::fs::read_dir(sdk.join("ndk")).ok()?.flatten().map(|it| it.path()).collect();
        all.sort();
        all.pop()
    };
    let ndk = ndk.or_else(newest).ok_or("There is no NDK: ANDROID_NDK_ROOT has to name it")?;
    let system = if cfg!(target_os = "macos") { "darwin-x86_64" } else { "linux-x86_64" };
    let chain = ndk.join("toolchains/llvm/prebuilt").join(system);
    let bin = chain.join("bin");
    let clang = bin.join(format!("{}{SDK}-clang", arch.rust));
    let more = bin.join(format!("{}{SDK}-clang++", arch.rust));
    let under = arch.rust.replace('-', "_");
    let mut path = vec![bin.clone()];
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let path = std::env::join_paths(path).map_err(|error| error.to_string())?;
    let sysroot = format!("--sysroot={}", chain.join("sysroot").display());
    let environment = vec![
        ("PATH".into(), path.into()),
        // OpenSSL looks for it there.
        ("ANDROID_NDK_ROOT".into(), ndk.clone()),
        (format!("CARGO_TARGET_{}_LINKER", under.to_uppercase()), clang.clone()),
        (format!("CC_{under}"), clang.clone()),
        (format!("CXX_{under}"), more.clone()),
        (format!("AR_{under}"), bin.join("llvm-ar")),
        (format!("BINDGEN_EXTRA_CLANG_ARGS_{under}"), sysroot.into()),
    ];
    Ok((ndk, environment))
}

/// The same for the build of libvpx, which knows nothing of targets.
fn plain(environment: &[(String, PathBuf)]) -> Vec<(String, PathBuf)> {
    let name = |name: &str| ["CC", "CXX", "AR"].into_iter().find(|it| name.starts_with(&format!("{it}_")));
    let named = environment.iter().filter_map(|(from, to)| Some((name(from)?.to_owned(), to.clone())));
    let rest = environment.iter().filter(|(name, _)| name == "PATH").cloned();
    named.chain(rest).collect()
}

/// Android wants pages of this size from 2025 on.
const PAGES: &str = "link-arg=-Wl,-z,max-page-size=16384";

/// An app for Android: what can be installed, and with `release` also what
/// goes to a store. The files are in `out`; the result has those to install.
pub(super) fn android(work: &Path, out: &Path, release: bool) -> Result<Vec<String>, String> {
    let sdk = place("ANDROID_HOME", "the SDK of Android")?;
    let qt = place("FERRIX_QT", "the directory with the kits of Qt, such as ~/Qt/6.11.3")?;
    let wanted = std::env::var("FERRIX_ABIS").ok();
    let wants = |arch: &&Arch| wanted.as_deref().is_none_or(|all| all.split(',').any(|abi| abi == arch.abi));
    let archs: Vec<&Arch> = ANDROID.iter().filter(wants).collect();
    let first = archs.first().ok_or("FERRIX_ABIS names no processor: arm64-v8a, x86_64")?;
    let libs = work.join("libs");
    let mut kit = PathBuf::new();
    for arch in &archs {
        let (found, mut environment) = ndk(arch, &sdk)?;
        kit = found;
        let vpx = vpx(arch, &plain(&environment))?;
        environment.push(("VPX_LIB_DIR".into(), vpx.join("lib")));
        environment.push(("VPX_INCLUDE_DIR".into(), vpx.join("include")));
        environment.push(("QMAKE".into(), qt.join(arch.kit).join("bin/qmake")));
        cargo(arch, release, &environment, &["-p", "ferrix-app", "--lib", "--crate-type", "staticlib"])?;
        let push = ["-p", "ferrix-push", "--lib", "--crate-type", "cdylib", "--", "-C", PAGES];
        cargo(arch, release, &environment, &push)?;
        let to = libs.join(arch.abi);
        for name in ["libferrix_app.a", "libferrix_push.so"] {
            copy(&made(arch, release, name), &to.join(name))?;
        }
        copy(&vpx.join("lib/libvpx.a"), &to.join("libvpx.a"))?;
    }
    // The licenses go into the app, next to what it is made of.
    let source = crate::root().join("packaging/mobile/android");
    let package = work.join("android");
    for file in files(&source)? {
        copy(&file, &package.join(file.strip_prefix(&source).map_err(|error| error.to_string())?))?;
    }
    if release {
        licenses::put(&package.join("assets/licenses"), true, Some(first.rust))?;
    }
    let build = work.join("build");
    let signed = std::env::var_os("QT_ANDROID_KEYSTORE_PATH").is_some();
    let abis: Vec<&str> = archs.iter().map(|arch| arch.abi).collect();
    run(Command::new(qt.join(first.kit).join("bin/qt-cmake"))
        .arg("-S")
        .arg(absolute(&crate::root().join("packaging/mobile"))?)
        .arg("-B")
        .arg(&build)
        .args(["-G", "Ninja"])
        .arg(define("QT_HOST_PATH", &host(&qt)?))
        .arg(define("ANDROID_SDK_ROOT", &sdk))
        .arg(define("ANDROID_NDK_ROOT", &kit))
        .arg(format!("-DANDROID_PLATFORM=android-{SDK}"))
        .arg(define("FERRIX_LIBS", &libs))
        .arg(define("FERRIX_ANDROID", &package))
        .arg(format!("-DFERRIX_VERSION={VERSION}"))
        .arg(format!("-DQT_ANDROID_ABIS={}", abis.join(";")))
        // Each processor after the first has a build of its own.
        .arg("-DQT_ANDROID_MULTI_ABI_FORWARD_VARS=FERRIX_LIBS;FERRIX_ANDROID;FERRIX_VERSION;ANDROID_PLATFORM")
        // Each processor gets an app of its own, which is signed below.
        .arg("-DQT_ANDROID_SIGN_APK=false")
        .arg(format!("-DQT_ANDROID_SIGN_AAB={signed}"))
        .arg(format!("-DCMAKE_BUILD_TYPE={}", if release { "Release" } else { "Debug" })))?;
    run(Command::new("cmake").arg("--build").arg(&build).args(["--target", "apk"]))?;
    let apk = find(&build, "apk")?;
    if !release {
        let file = format!("ferrix-{VERSION}-android-debug.apk");
        copy(&apk, &out.join(&file))?;
        return Ok(vec![file]);
    }
    bundle(&build, out)?;
    let key = if signed { Key::Given } else { Key::Made(test_key(work)?) };
    // One app for each processor: with all of them, it is twice as large.
    let mut made = Vec::new();
    for arch in &archs {
        made.push(only(arch, &archs, &apk, work, out, &sdk, &key)?);
    }
    Ok(made)
}

/// What an app is signed with.
enum Key {
    /// The one from the variables that Qt knows too.
    Given,
    /// One that is made for this package only: no other app can take its place.
    Made(PathBuf),
}

/// Android installs nothing without a signature.
fn test_key(work: &Path) -> Result<PathBuf, String> {
    let key = work.join("test.keystore");
    // That of the build before, if there was one.
    let _ = std::fs::remove_file(&key);
    let name = ["-alias", "test", "-storepass", "testing", "-keypass", "testing", "-dname", "CN=Ferrix test"];
    run(Command::new("keytool")
        .args(["-genkeypair", "-keyalg", "RSA", "-keysize", "2048", "-validity", "365", "-keystore"])
        .arg(&key)
        .args(name))?;
    Ok(key)
}

/// The newest of the build-tools that has a tool.
fn build_tool(sdk: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = sdk.join("build-tools");
    let all = std::fs::read_dir(&dir).map_err(|error| at(&dir, &error))?;
    let found = all.flatten().map(|dir| dir.path().join(name)).filter(|it| it.is_file());
    found.max().ok_or_else(|| format!("{name} is missing; it is a part of the build-tools"))
}

/// The app for one processor, made of that for all.
fn only(
    arch: &Arch,
    archs: &[&Arch],
    all: &Path,
    work: &Path,
    out: &Path,
    sdk: &Path,
    key: &Key,
) -> Result<String, String> {
    let test = if matches!(key, Key::Given) { "" } else { "-test" };
    let file = format!("ferrix-{VERSION}-android{test}-{}.apk", arch.abi);
    let part = work.join(format!("{}.apk", arch.abi));
    copy(all, &part)?;
    let others: Vec<String> =
        archs.iter().filter(|it| it.abi != arch.abi).map(|it| format!("lib/{}/*", it.abi)).collect();
    if !others.is_empty() {
        run(Command::new("zip").args(["-q", "-d"]).arg(&part).args(others))?;
    }
    // Gradle leaves the classes as they are. Packed, they are half as large.
    let classes = work.join("classes");
    if classes.exists() {
        std::fs::remove_dir_all(&classes).map_err(|error| at(&classes, &error))?;
    }
    std::fs::create_dir_all(&classes).map_err(|error| at(&classes, &error))?;
    run(Command::new("unzip").args(["-q", "-o"]).arg(&part).arg("classes*.dex").arg("-d").arg(&classes))?;
    let dex: Vec<PathBuf> = files(&classes)?;
    run(Command::new("zip").args(["-q", "-j", "-9"]).arg(&part).args(&dex))?;
    let aligned = work.join(format!("{}-aligned.apk", arch.abi));
    run(Command::new(build_tool(sdk, "zipalign")?).args(["-f", "4"]).arg(&part).arg(&aligned))?;
    let mut signer = Command::new(build_tool(sdk, "apksigner")?);
    signer.args(["sign", "--v4-signing-enabled", "false", "--ks"]);
    match key {
        Key::Given => {
            let store = std::env::var_os("QT_ANDROID_KEYSTORE_PATH").unwrap_or_default();
            let alias = std::env::var_os("QT_ANDROID_KEYSTORE_ALIAS").unwrap_or_default();
            signer.arg(store).arg("--ks-key-alias").arg(alias);
            signer.args(["--ks-pass", "env:QT_ANDROID_KEYSTORE_STORE_PASS"]);
            signer.args(["--key-pass", "env:QT_ANDROID_KEYSTORE_KEY_PASS"]);
        }
        Key::Made(store) => {
            signer.arg(store).args(["--ks-pass", "pass:testing"]);
        }
    }
    run(signer.arg("--out").arg(out.join(&file)).arg(&aligned))?;
    Ok(file)
}

/// What a store wants to have in place of an app.
fn bundle(build: &Path, out: &Path) -> Result<(), String> {
    run(Command::new("cmake").arg("--build").arg(build).args(["--target", "aab"]))?;
    copy(&find(build, "aab")?, &out.join(format!("ferrix-{VERSION}-android.aab")))
}

fn define(name: &str, path: &Path) -> String {
    format!("-D{name}={}", path.display())
}

/// The newest file of a kind in what gradle has made.
fn find(build: &Path, kind: &str) -> Result<PathBuf, String> {
    let all = files(&build.join("android-build/build/outputs"))?;
    let found = all.into_iter().filter(|file| file.extension().is_some_and(|it| it == kind));
    found
        .max_by_key(|file| file.metadata().and_then(|it| it.modified()).ok())
        .ok_or_else(|| format!("gradle has made no .{kind}"))
}

/// An app for iOS. With `release` for devices, and without a signature: only
/// whoever has an account at Apple can make one. Otherwise for the simulator.
pub(super) fn ios(work: &Path, out: &Path, release: bool) -> Result<String, String> {
    let qt = place("FERRIX_QT", "the directory with the kits of Qt, such as ~/Qt/6.11.3")?;
    let (arch, system) = if release { (&DEVICE, "iphoneos") } else { (&SIMULATOR, "iphonesimulator") };
    let sdk = output(Command::new("xcrun").args(["--sdk", system, "--show-sdk-path"]))?;
    let under = arch.rust.replace('-', "_");
    let mut environment = vec![
        ("IPHONEOS_DEPLOYMENT_TARGET".to_owned(), PathBuf::from("17.0")),
        (format!("BINDGEN_EXTRA_CLANG_ARGS_{under}"), format!("-isysroot {}", sdk.trim()).into()),
    ];
    let vpx = vpx(arch, &environment)?;
    environment.push(("VPX_LIB_DIR".into(), vpx.join("lib")));
    environment.push(("VPX_INCLUDE_DIR".into(), vpx.join("include")));
    environment.push(("QMAKE".into(), qt.join(arch.kit).join("bin/qmake")));
    cargo(arch, release, &environment, &["-p", "ferrix-app", "--lib", "--crate-type", "staticlib"])?;
    let libs = work.join("libs");
    copy(&made(arch, release, "libferrix_app.a"), &libs.join("libferrix_app.a"))?;
    copy(&vpx.join("lib/libvpx.a"), &libs.join("libvpx.a"))?;
    let build = work.join("build");
    run(Command::new(qt.join(arch.kit).join("bin/qt-cmake"))
        .arg("-S")
        .arg(absolute(&crate::root().join("packaging/mobile"))?)
        .arg("-B")
        .arg(&build)
        .args(["-G", "Xcode"])
        .arg(define("QT_HOST_PATH", &host(&qt)?))
        .arg(define("FERRIX_LIBS", &libs))
        .arg(format!("-DCMAKE_OSX_SYSROOT={system}"))
        .arg(format!("-DCMAKE_OSX_ARCHITECTURES={}", arch.abi))
        .arg(format!("-DFERRIX_VERSION={VERSION}")))?;
    let config = if release { "Release" } else { "Debug" };
    run(Command::new("cmake").arg("--build").arg(&build).args([
        "--config",
        config,
        "--",
        "-sdk",
        system,
        "CODE_SIGNING_ALLOWED=NO",
    ]))?;
    let app = build.join(format!("{config}-{system}/ferrix.app"));
    licenses::put(&app.join("licenses"), true, Some(arch.rust))?;
    let file = if release {
        format!("ferrix-{VERSION}-ios-unsigned.ipa")
    } else {
        format!("ferrix-{VERSION}-ios-simulator.zip")
    };
    let payload = work.join("image/Payload/Ferrix.app");
    create(payload.parent().unwrap_or(work))?;
    run(Command::new("ditto").arg(&app).arg(&payload))?;
    write(&work.join("image/README.txt"), "Ferrix for iOS, without a signature of Apple.\n")?;
    run(Command::new("ditto").args(["-c", "-k"]).arg(work.join("image")).arg(out.join(&file)))?;
    Ok(file)
}
