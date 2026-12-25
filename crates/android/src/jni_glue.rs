//! What the Kotlin side calls. One game at a time, held behind a lock.

use crate::{Key, Session};
use jni::JNIEnv;
use jni::objects::{JByteBuffer, JClass, JShortArray, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use notsyncing_audio::Mixer;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The synthesiser, for the thread that feeds the sound output. It is kept
/// apart from the session so that thread never waits on a frame being drawn.
static SOUND: Mutex<Option<Arc<Mutex<Mixer>>>> = Mutex::new(None);

/// Runs `f` on the running game, if there is one. A panic inside a call
/// from Java cannot unwind into the JVM: it aborts the process, which is
/// memory-safe and is what a bug here should do. So the lock is never found
/// poisoned in practice; if it ever were, that is treated as no game.
fn with<T>(default: T, f: impl FnOnce(&mut Session) -> T) -> T {
    match SESSION.lock() {
        Ok(mut guard) => guard.as_mut().map_or(default, f),
        Err(_) => default,
    }
}

// SAFETY, for every `no_mangle` below: these names are fixed by JNI and are
// unique to this library; the signatures match the `external` declarations
// in `Native.kt`.

/// `Native.start(seed, today, dataDir)`: starts a game, replacing any that
/// is running.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_start(
    mut env: JNIEnv,
    _class: JClass,
    seed: jlong,
    today: jint,
    data_dir: JString,
) {
    let dir: Option<PathBuf> = env
        .get_string(&data_dir)
        .ok()
        .map(|s| PathBuf::from(String::from(s)));
    let session = Session::new(seed as u64, today.max(0) as u32, dir);
    if let Ok(mut guard) = SESSION.lock() {
        *guard = Some(session);
    }
}

/// `Native.frame(buffer, width, height, dtMs)`: draws into a direct byte
/// buffer of `width * height * 4` bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_frame(
    env: JNIEnv,
    _class: JClass,
    buffer: JByteBuffer,
    width: jint,
    height: jint,
    dt_ms: jint,
) -> jboolean {
    let (Ok(ptr), Ok(len)) = (
        env.get_direct_buffer_address(&buffer),
        env.get_direct_buffer_capacity(&buffer),
    ) else {
        return 0;
    };
    if ptr.is_null() || width <= 0 || height <= 0 {
        return 0;
    }
    // SAFETY: `ptr` and `len` describe the direct buffer the caller passed,
    // which the JVM keeps alive and unmoved for the length of this call, and
    // which nothing else touches meanwhile: the Kotlin side only reads it
    // after `frame` returns.
    let out = unsafe { std::slice::from_raw_parts_mut(ptr, len) };
    let drawn = with(false, |s| {
        s.frame(out, width as u32, height as u32, dt_ms.max(0) as u32)
    });
    jboolean::from(drawn)
}

/// `Native.tap(x, y)`: a touch, in the coordinates of the last frame.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_tap(
    _env: JNIEnv,
    _class: JClass,
    x: jfloat,
    y: jfloat,
) {
    with((), |s| s.tap(x, y));
}

/// `Native.back()`: the system back gesture.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_back(_env: JNIEnv, _class: JClass) {
    with((), Session::back);
}

/// `Native.key(code)`: a hardware key; see [`Key::from_code`].
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_key(
    _env: JNIEnv,
    _class: JClass,
    code: jint,
) {
    if let Some(key) = Key::from_code(code) {
        with((), |s| s.key(key));
    }
}

/// `Native.pause()`: save everything now.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_pause(_env: JNIEnv, _class: JClass) {
    with((), Session::persist);
}

/// `Native.shouldQuit()`: the player chose to leave.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_shouldQuit(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    jboolean::from(with(false, |s| s.should_quit()))
}

/// `Native.audioStart(sampleRate)`: sound will be asked for at this rate.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_audioStart(
    _env: JNIEnv,
    _class: JClass,
    sample_rate: jint,
) {
    let mixer = with(None, |s| Some(s.start_sound(sample_rate.max(0) as u32)));
    if let Ok(mut guard) = SOUND.lock() {
        *guard = mixer;
    }
}

/// `Native.audioFill(samples)`: fills an array with interleaved stereo
/// 16-bit samples. Called from the app's sound thread, over and over.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dustinmcafee_notsyncing_Native_audioFill(
    env: JNIEnv,
    _class: JClass,
    samples: JShortArray,
) {
    let Ok(len) = env.get_array_length(&samples) else {
        return;
    };
    let mut out = vec![0i16; len.max(0) as usize];
    // The outer lock is held only long enough to find the mixer.
    let mixer = SOUND.lock().ok().and_then(|guard| guard.clone());
    if let Some(mixer) = mixer
        && let Ok(mut mixer) = mixer.lock()
    {
        mixer.fill_i16(&mut out);
    }
    // With no game or no mixer this writes silence, which is right.
    let _ = env.set_short_array_region(&samples, 0, &out);
}
