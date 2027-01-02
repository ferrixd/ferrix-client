//! The two functions of `chat.ferrix.app.Push`.

use std::path::PathBuf;

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jlong, jstring};

use crate::Shelf;

fn text(env: &mut JNIEnv<'_>, text: &JString<'_>) -> Option<String> {
    if text.is_null() {
        return None;
    }
    env.get_string(text).ok().map(Into::into)
}

// SAFETY: Java looks for a function of just this name, and nobody else has one.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_chat_ferrix_app_Push_read(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    dir: JString<'_>,
    network: jlong,
    body: JByteArray<'_>,
) -> jstring {
    let found = text(&mut env, &dir).zip(env.convert_byte_array(&body).ok());
    let news = found.and_then(|(dir, body)| Shelf::load(&PathBuf::from(dir)).notice(network, &body));
    let news = news.and_then(|news| env.new_string(news).ok());
    news.map_or(std::ptr::null_mut(), JString::into_raw)
}

// SAFETY: as above.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_chat_ferrix_app_Push_keep(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    dir: JString<'_>,
    network: jlong,
    endpoint: JString<'_>,
) -> jboolean {
    let Some(dir) = text(&mut env, &dir).map(PathBuf::from) else { return 0 };
    let endpoint = text(&mut env, &endpoint);
    let mut shelf = Shelf::load(&dir);
    jboolean::from(shelf.set_endpoint(network, endpoint.as_deref()) && shelf.save(&dir).is_ok())
}
