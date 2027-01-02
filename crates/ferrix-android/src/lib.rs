//! What Ferrix asks of Android, and what Android tells.
//!
//! Most of Android can only be reached from Java. The class `Ferrix` in
//! `packaging/mobile/android` does that work. Two ways lead there and back:
//! [`ask`] calls it with the name of a thing and JSON, and it calls back with
//! JSON for [`listen`]. Pictures of the camera have a way of their own.
//!
//! Elsewhere this crate is empty.

#![cfg(target_os = "android")]

use std::ffi::{CString, c_char, c_void};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use jni::errors::Error;
use jni::objects::{GlobalRef, JByteBuffer, JClass, JObject, JString, JValue};
use jni::sys::{JNI_VERSION_1_6, jint};
use jni::{JNIEnv, JavaVM, NativeMethod};
use serde_json::Value;

/// The class that does the work.
const CLASS: &str = "chat/ferrix/app/Ferrix";

struct Java {
    vm: JavaVM,
    class: GlobalRef,
}

static JAVA: OnceLock<Java> = OnceLock::new();

type Listener = Box<dyn Fn(String) + Send>;

/// What Java says, until somebody listens.
enum Ear {
    Waiting(Vec<String>),
    Listening(Listener),
}

static EAR: Mutex<Ear> = Mutex::new(Ear::Waiting(Vec::new()));

/// More than this is not kept while nobody listens.
const MOST: usize = 100;

/// A picture as Android gives it.
#[derive(Debug, Clone, Copy)]
pub enum Frame<'a> {
    /// Of the camera.
    Yuv(Yuv<'a>),
    /// Of the screen: four bytes for each pixel, and the bytes from one line
    /// to the next.
    Rgba { width: u32, height: u32, data: &'a [u8], line: usize },
}

/// A picture in YUV 4:2:0.
#[derive(Debug, Clone, Copy)]
pub struct Yuv<'a> {
    pub width: u32,
    pub height: u32,
    /// The planes, with the bytes from one line to the next.
    pub y: (&'a [u8], usize),
    pub u: (&'a [u8], usize),
    pub v: (&'a [u8], usize),
    /// The bytes from one value of U or V to the next.
    pub step: usize,
    /// How far it has to be turned to the right, in degrees.
    pub turn: u32,
}

/// Where a picture comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    Camera,
    Screen,
}

type Viewer = Arc<dyn Fn(Frame<'_>) + Send + Sync>;

static VIEWERS: Mutex<[Option<Viewer>; 2]> = Mutex::new([None, None]);

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Android has loaded the library: `JNI_OnLoad` in `main.cpp` calls this.
// SAFETY: no other library has a function of this name.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn ferrix_loaded(vm: JavaVM) -> jint {
    match prepare(vm) {
        Ok(()) => JNI_VERSION_1_6,
        Err(error) => {
            tracing::error!("Java cannot be reached: {error}");
            jni::sys::JNI_ERR
        }
    }
}

fn prepare(vm: JavaVM) -> Result<(), Error> {
    let mut env = vm.get_env()?;
    // Only here Java looks for classes where those of the app are.
    let class = env.find_class(CLASS)?;
    let methods = [
        NativeMethod {
            name: "tell".into(),
            sig: "(Ljava/lang/String;)V".into(),
            fn_ptr: tell as *mut c_void,
        },
        NativeMethod {
            name: "show".into(),
            sig: "(IILjava/nio/ByteBuffer;ILjava/nio/ByteBuffer;ILjava/nio/ByteBuffer;III)V".into(),
            fn_ptr: show as *mut c_void,
        },
        NativeMethod {
            name: "showScreen".into(),
            sig: "(IILjava/nio/ByteBuffer;I)V".into(),
            fn_ptr: show_screen as *mut c_void,
        },
    ];
    env.register_native_methods(&class, &methods)?;
    let context = env.call_static_method(&class, "context", "()Landroid/content/Context;", &[])?.l()?;
    let context = env.new_global_ref(context)?;
    let class = env.new_global_ref(class)?;
    // The sound wants to know both as well.
    // SAFETY: the machine and the context stay as long as the program: the
    // reference is never given back. This is called once.
    #[allow(unsafe_code)]
    unsafe {
        ndk_context::initialize_android_context(
            vm.get_java_vm_pointer().cast(),
            context.as_obj().as_raw().cast(),
        );
    }
    std::mem::forget(context);
    let _ = JAVA.set(Java { vm, class });
    Ok(())
}

/// Lets Java do something and waits for its answer. `None` if there is none,
/// or if it went wrong.
pub fn ask(what: &str, with: &Value) -> Option<String> {
    let java = JAVA.get()?;
    let answer = (|| {
        let mut env = java.vm.attach_current_thread()?;
        env.with_local_frame(8, |env| {
            let (what, with) = (env.new_string(what)?, env.new_string(with.to_string())?);
            // SAFETY of the types: this reference was made from a class.
            let class: &JClass<'_> = java.class.as_obj().into();
            let signature = "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;";
            let arguments = [JValue::Object(&what), JValue::Object(&with)];
            let answer = env.call_static_method(class, "ask", signature, &arguments);
            if env.exception_check()? {
                env.exception_describe()?;
                env.exception_clear()?;
            }
            let answer = answer?.l()?;
            if answer.is_null() {
                return Ok(None);
            }
            Ok::<_, Error>(Some(env.get_string(&JString::from(answer))?.into()))
        })
    })();
    answer.unwrap_or_else(|error| {
        tracing::warn!("Android did not do \"{what}\": {error}");
        None
    })
}

/// Hears what Java says from now on, and what it has said before.
pub fn listen(listener: impl Fn(String) + Send + 'static) {
    let mut ear = locked(&EAR);
    if let Ear::Waiting(waiting) = &mut *ear {
        waiting.drain(..).for_each(&listener);
    }
    *ear = Ear::Listening(Box::new(listener));
}

/// Nobody listens any more.
pub fn hang_up() {
    *locked(&EAR) = Ear::Waiting(Vec::new());
}

/// Gets the pictures of the camera or the screen, in place of whoever had
/// them.
pub fn view(from: From, viewer: impl Fn(Frame<'_>) + Send + Sync + 'static) {
    locked(&VIEWERS)[from as usize] = Some(Arc::new(viewer));
}

/// Nobody looks at these pictures any more.
pub fn look_away(from: From) {
    locked(&VIEWERS)[from as usize] = None;
}

extern "system" fn tell(mut env: JNIEnv<'_>, _class: JClass<'_>, json: JString<'_>) {
    let Ok(json) = env.get_string(&json).map(Into::into) else { return };
    match &mut *locked(&EAR) {
        Ear::Waiting(waiting) if waiting.len() < MOST => waiting.push(json),
        Ear::Waiting(_) => {}
        Ear::Listening(listener) => listener(json),
    }
}

/// The bytes of a buffer, as long as `_buffer` is there.
fn bytes<'a>(env: &JNIEnv<'_>, buffer: &'a JByteBuffer<'_>) -> Option<&'a [u8]> {
    let start = env.get_direct_buffer_address(buffer).ok()?;
    let size = env.get_direct_buffer_capacity(buffer).ok()?;
    // SAFETY: Java says where the buffer is and how long. It gives it back
    // only after `show` has returned.
    #[allow(unsafe_code)]
    Some(unsafe { std::slice::from_raw_parts(start, size) })
}

fn size(number: jint) -> usize {
    usize::try_from(number).unwrap_or(0)
}

fn viewer(from: From) -> Option<Viewer> {
    locked(&VIEWERS)[from as usize].clone()
}

extern "system" fn show_screen(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
    data: JObject<'_>,
    line: jint,
) {
    let data = JByteBuffer::from(data);
    if let (Some(viewer), Some(data)) = (viewer(From::Screen), bytes(&env, &data)) {
        let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
        viewer(Frame::Rgba { width, height, data, line: size(line) });
    }
}

#[allow(clippy::too_many_arguments)]
extern "system" fn show(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
    y: JObject<'_>,
    y_line: jint,
    u: JObject<'_>,
    uv_line: jint,
    v: JObject<'_>,
    v_line: jint,
    step: jint,
    turn: jint,
) {
    let Some(viewer) = viewer(From::Camera) else { return };
    let (y, u, v) = (JByteBuffer::from(y), JByteBuffer::from(u), JByteBuffer::from(v));
    if let (Some(y), Some(u), Some(v)) = (bytes(&env, &y), bytes(&env, &u), bytes(&env, &v)) {
        viewer(Frame::Yuv(Yuv {
            width: width.unsigned_abs(),
            height: height.unsigned_abs(),
            y: (y, size(y_line)),
            u: (u, size(uv_line)),
            v: (v, size(v_line)),
            step: size(step),
            turn: turn.unsigned_abs(),
        }));
    }
}

/// Writes lines into the log of Android; nobody sees what goes to the usual
/// places.
#[derive(Debug, Default, Clone, Copy)]
pub struct Log;

impl std::io::Write for Log {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        #[link(name = "log")]
        #[allow(unsafe_code)]
        unsafe extern "C" {
            fn __android_log_write(level: i32, tag: *const c_char, text: *const c_char) -> i32;
        }
        /// The level "info". What matters is in the line itself.
        const INFO: i32 = 4;
        let line = CString::new(text.trim_ascii_end()).unwrap_or_default();
        // SAFETY: both texts end with a zero and live until it returns.
        #[allow(unsafe_code)]
        unsafe {
            __android_log_write(INFO, c"Ferrix".as_ptr(), line.as_ptr());
        }
        Ok(text.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
