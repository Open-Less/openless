use jni::{
    objects::{GlobalRef, JClass, JObject, JString, JValue},
    JNIEnv, JavaVM,
};
use std::sync::{Arc, Mutex, OnceLock};

struct Context {
    vm: JavaVM,
    application: GlobalRef,
    loader: GlobalRef,
}
static CONTEXT: OnceLock<Mutex<Option<Arc<Context>>>> = OnceLock::new();

pub fn register(env: &mut JNIEnv, supplied: JObject) -> Result<(), String> {
    let application = env
        .call_method(
            &supplied,
            "getApplicationContext",
            "()Landroid/content/Context;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|_| "application context unavailable")?;
    if application.is_null() {
        return Err("application context unavailable".into());
    }
    let loader = env
        .call_method(
            &application,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .and_then(|v| v.l())
        .map_err(|_| "application classloader unavailable")?;
    let new = Arc::new(Context {
        vm: env.get_java_vm().map_err(|_| "JVM unavailable")?,
        application: env
            .new_global_ref(application)
            .map_err(|_| "application reference unavailable")?,
        loader: env
            .new_global_ref(loader)
            .map_err(|_| "classloader reference unavailable")?,
    });
    *CONTEXT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| "context lock poisoned")? = Some(new);
    Ok(())
}

pub fn present() -> bool {
    CONTEXT
        .get()
        .and_then(|c| c.lock().ok())
        .is_some_and(|c| c.is_some())
}

pub fn with<R>(
    f: impl for<'a> FnOnce(&mut JNIEnv<'a>, &JObject<'a>, &JObject<'a>) -> Result<R, String>,
) -> Result<R, String> {
    let registered = CONTEXT
        .get()
        .ok_or("application context not registered")?
        .lock()
        .map_err(|_| "context lock poisoned")?
        .clone()
        .ok_or("application context not registered")?;
    let mut env = registered
        .vm
        .attach_current_thread()
        .map_err(|_| "attach JNI thread failed")?;
    let result = f(
        &mut env,
        registered.application.as_obj(),
        registered.loader.as_obj(),
    );
    if env.exception_check().unwrap_or(true) {
        let _ = env.exception_clear();
        return Err("Android platform call failed".into());
    }
    result
}

pub fn class<'a>(
    env: &mut JNIEnv<'a>,
    loader: &JObject<'a>,
    name: &str,
) -> Result<JClass<'a>, String> {
    let name = env.new_string(name).map_err(|_| "JNI string unavailable")?;
    env.call_method(
        loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(name.as_ref())],
    )
    .and_then(|v| v.l())
    .map(JClass::from)
    .map_err(|_| "Android class unavailable".into())
}

pub fn files_dir() -> Result<std::path::PathBuf, String> {
    with(|env, app, _| {
        let file = env
            .call_method(app, "getFilesDir", "()Ljava/io/File;", &[])
            .and_then(|v| v.l())
            .map_err(|_| "filesDir unavailable")?;
        let text = env
            .call_method(file, "getAbsolutePath", "()Ljava/lang/String;", &[])
            .and_then(|v| v.l())
            .map_err(|_| "filesDir path unavailable")?;
        let path: String = env
            .get_string(&JString::from(text))
            .map_err(|_| "filesDir encoding invalid")?
            .into();
        let path = std::path::PathBuf::from(path);
        if !path.is_absolute() {
            return Err("filesDir must be absolute".into());
        }
        Ok(path)
    })
}

pub fn install_bundled_asr(directory: &std::path::Path) -> Result<(), String> {
    let directory = directory.to_str().ok_or("ModelStore path is not UTF-8")?;
    with(|env, app, loader| {
        let cls = class(env, loader, "com.openless.app.BundledAsrModel")?;
        let path = env.new_string(directory).map_err(|e| e.to_string())?;
        env.call_static_method(
            cls,
            "install",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(app), JValue::Object(path.as_ref())],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn reject_main_thread() -> Result<(), String> {
    with(|env, _, _| {
        let looper = env
            .find_class("android/os/Looper")
            .map_err(|_| "Looper unavailable")?;
        let current = env
            .call_static_method(&looper, "myLooper", "()Landroid/os/Looper;", &[])
            .and_then(|v| v.l())
            .map_err(|_| "Looper unavailable")?;
        let main = env
            .call_static_method(looper, "getMainLooper", "()Landroid/os/Looper;", &[])
            .and_then(|v| v.l())
            .map_err(|_| "Looper unavailable")?;
        if !current.is_null()
            && env
                .is_same_object(current, main)
                .map_err(|_| "Looper identity unavailable")?
        {
            return Err("native Core initialization and commands require a worker thread".into());
        }
        Ok(())
    })
}

pub fn vault(method: &str, bytes: Option<(&[u8], &[u8])>) -> Result<Vec<u8>, String> {
    with(|env, _, loader| {
        let cls = class(env, loader, "com.openless.app.OpenLessCredentialVault")?;
        let value = if let Some((packet, aad)) = bytes {
            let packet = env
                .byte_array_from_slice(packet)
                .map_err(|_| "vault packet unavailable")?;
            let aad = env
                .byte_array_from_slice(aad)
                .map_err(|_| "vault AAD unavailable")?;
            env.call_static_method(
                cls,
                method,
                "([B[B)[B",
                &[
                    JValue::Object(packet.as_ref()),
                    JValue::Object(aad.as_ref()),
                ],
            )
        } else {
            env.call_static_method(cls, method, "()[B", &[])
        };
        let value = value
            .and_then(|v| v.l())
            .map_err(|_| "credential vault unavailable")?;
        env.convert_byte_array(jni::objects::JByteArray::from(value))
            .map_err(|_| "credential vault response invalid".into())
    })
}

pub fn emit(kind: &str, payload: &str) -> Result<(), String> {
    with(|env, _, loader| {
        let cls = class(env, loader, "com.openless.app.mainui.core.NativeCoreEvents")?;
        let kind = env
            .new_string(kind)
            .map_err(|_| "event string unavailable")?;
        let payload = env
            .new_string(payload)
            .map_err(|_| "event string unavailable")?;
        env.call_static_method(
            cls,
            "onCoreEvent",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(kind.as_ref()),
                JValue::Object(payload.as_ref()),
            ],
        )
        .map_err(|_| "Core UI event receiver unavailable")?;
        Ok(())
    })
}

pub fn legacy_capsule(state: &str, message: &str, level: f32, session: &str) -> Result<(), String> {
    with(|env, _, loader| {
        let cls = class(env, loader, "com.openless.app.OpenLessOverlayBridge")?;
        let state = env.new_string(state).map_err(|_| "event unavailable")?;
        let message = env.new_string(message).map_err(|_| "event unavailable")?;
        let session = env.new_string(session).map_err(|_| "event unavailable")?;
        env.call_static_method(
            cls,
            "onCapsuleStateChangedWithSession",
            "(Ljava/lang/String;Ljava/lang/String;FLjava/lang/String;)V",
            &[
                JValue::Object(state.as_ref()),
                JValue::Object(message.as_ref()),
                JValue::Float(level),
                JValue::Object(session.as_ref()),
            ],
        )
        .map_err(|_| "overlay callback unavailable")?;
        Ok(())
    })
}

pub fn ime_event(value: &serde_json::Value) -> Result<(), String> {
    with(|env, _, loader| {
        let cls = class(env, loader, "com.openless.app.OpenLessOverlayBridge")?;
        let text = env
            .new_string(value.to_string())
            .map_err(|_| "event unavailable")?;
        env.call_static_method(
            cls,
            "onImeSessionEvent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(text.as_ref())],
        )
        .map_err(|_| "IME callback unavailable")?;
        Ok(())
    })
}
