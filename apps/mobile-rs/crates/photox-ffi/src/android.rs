//! Android JNI bridge to the hand-compiled `AndroidHelpers` Java class.

use std::sync::OnceLock;

use android_activity::AndroidApp;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};

const HELPER_CLASS: &str = "com.photox.photox_mobile.AndroidHelpers";

struct Bridge {
    vm: usize,
    activity: GlobalRef,
}

// The JVM pointer is stable for the process lifetime and GlobalRef is a JVM
// global reference safe to share across attached threads.
unsafe impl Send for Bridge {}
unsafe impl Sync for Bridge {}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();
static DATA_DIR: OnceLock<String> = OnceLock::new();

/// Captures the JavaVM and Activity reference needed by every helper call.
pub fn init(app: &AndroidApp) -> Result<(), String> {
    if BRIDGE.get().is_some() {
        return Ok(());
    }
    if let Some(path) = app.internal_data_path() {
        let _ = DATA_DIR.set(path.to_string_lossy().to_string());
    }
    let vm_ptr = app.vm_as_ptr() as usize;
    let activity_ptr = app.activity_as_ptr();
    let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }
        .map_err(|e| format!("JavaVM::from_raw: {e}"))?;
    let mut guard = vm
        .attach_current_thread()
        .map_err(|e| format!("attach current thread: {e}"))?;
    let env: &mut JNIEnv = &mut guard;
    let activity_obj = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
    let activity = env
        .new_global_ref(&activity_obj)
        .map_err(|e| format!("new_global_ref(activity): {e}"))?;
    let _ = BRIDGE.set(Bridge {
        vm: vm_ptr,
        activity,
    });
    Ok(())
}

/// App-private files directory (`Context.getFilesDir()`).
pub fn app_files_dir() -> Option<String> {
    if let Some(dir) = DATA_DIR.get() {
        return Some(dir.clone());
    }
    dispatch("filesDir", ["", "", "", ""])
        .ok()
        .filter(|s| !s.is_empty())
}

/// System bar insets in density-independent points: (top, bottom, left, right).
pub fn insets() -> Option<(f32, f32, f32, f32)> {
    let raw = dispatch("insets", ["", "", "", ""]).ok()?;
    let parts: Vec<f32> = raw
        .split(',')
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .collect();
    if parts.len() == 4 {
        Some((parts[0], parts[1], parts[2], parts[3]))
    } else {
        None
    }
}

pub fn secure_read() -> Result<Option<String>, String> {
    let raw = dispatch("secureRead", ["", "", "", ""])?;
    if raw.is_empty() {
        Ok(None)
    } else {
        Ok(Some(raw))
    }
}

pub fn secure_write(raw: &str) -> Result<(), String> {
    dispatch("secureWrite", [raw, "", "", ""]).map(|_| ())
}

pub fn secure_clear() -> Result<(), String> {
    dispatch("secureClear", ["", "", "", ""]).map(|_| ())
}

/// Calls `AndroidHelpers.dispatch(Context, request, a1, a2, a3, a4)`.
pub fn dispatch(request: &str, args: [&str; 4]) -> Result<String, String> {
    let bridge = BRIDGE
        .get()
        .ok_or_else(|| "Android bridge is not initialized".to_string())?;
    let vm = unsafe { JavaVM::from_raw(bridge.vm as *mut jni::sys::JavaVM) }
        .map_err(|e| format!("JavaVM::from_raw: {e}"))?;
    let mut guard = vm
        .attach_current_thread()
        .map_err(|e| format!("attach current thread: {e}"))?;
    let env: &mut JNIEnv = &mut guard;
    let activity = bridge.activity.as_obj();
    let class = match helper_class(env, activity) {
        Ok(class) => class,
        Err(error) => {
            log::error!("AndroidHelpers class lookup failed: {error}");
            return Err(error);
        }
    };
    let req = env
        .new_string(request)
        .map_err(|e| format!("new_string request: {e}"))?;
    let a1 = env
        .new_string(args[0])
        .map_err(|e| format!("new_string arg1: {e}"))?;
    let a2 = env
        .new_string(args[1])
        .map_err(|e| format!("new_string arg2: {e}"))?;
    let a3 = env
        .new_string(args[2])
        .map_err(|e| format!("new_string arg3: {e}"))?;
    let a4 = env
        .new_string(args[3])
        .map_err(|e| format!("new_string arg4: {e}"))?;
    let signature = "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;";
    let result = env.call_static_method(
        &class,
        "dispatch",
        signature,
        &[
            JValue::Object(activity),
            JValue::Object(&req),
            JValue::Object(&a1),
            JValue::Object(&a2),
            JValue::Object(&a3),
            JValue::Object(&a4),
        ],
    );
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            return Err(format!("JNI AndroidHelpers.dispatch({request}): {error}"));
        }
    };
    let object = value
        .l()
        .map_err(|e| format!("AndroidHelpers.dispatch({request}) return: {e}"))?;
    let string = JString::from(object);
    let text = env
        .get_string(&string)
        .map_err(|e| format!("AndroidHelpers.dispatch({request}) string: {e}"))?;
    let text = String::from(text);
    if text.starts_with("ERROR:") {
        log::error!("AndroidHelpers {request} failed: {text}");
        Err(text)
    } else {
        Ok(text)
    }
}

fn helper_class<'local>(
    env: &mut JNIEnv<'local>,
    activity: &JObject<'local>,
) -> Result<JClass<'local>, String> {
    let loader = env
        .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| format!("getClassLoader: {e}"))?
        .l()
        .map_err(|e| format!("getClassLoader return: {e}"))?;
    let name = env
        .new_string(HELPER_CLASS)
        .map_err(|e| format!("new_string helper class: {e}"))?;
    let class_obj = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )
        .map_err(|e| format!("loadClass {HELPER_CLASS}: {e}"))?
        .l()
        .map_err(|e| format!("loadClass return: {e}"))?;
    Ok(JClass::from(class_obj))
}
