//! The Windows audio devices the recorder asks about: the defaults, their names and the built-in microphone array.
use super::mic::log_once;
use wasapi::{Device, DeviceEnumerator, Direction, WasapiError};

/// The value, or None with the reason logged (once per reason: these are asked every 2 s).
fn logged<T>(what: &str, r: Result<T, WasapiError>) -> Option<T> {
    r.map_err(|e| log_once(format!("{what}: {e}"))).ok()
}

pub fn default_device(dir: Direction) -> Option<Device> {
    logged(
        "no default audio device",
        DeviceEnumerator::new().and_then(|e| e.get_default_device(dir)),
    )
}

pub fn default_id(dir: Direction) -> Option<String> {
    logged("audio device id", default_device(dir)?.get_id())
}

/// The friendly name of the input `id`, or of the default input when `id` is None.
pub fn input_name(id: Option<&str>) -> String {
    let dev = match id {
        Some(id) => logged(
            "the fallback microphone",
            DeviceEnumerator::new().and_then(|e| e.get_device(id)),
        ),
        None => default_device(Direction::Capture),
    };
    dev.and_then(|d| logged("audio device name", d.get_friendlyname()))
        .unwrap_or_else(|| "the input device".into())
}

/// The first input named like the Windows microphone array (the built-in mic on most laptops): (id, name).
pub fn array_mic() -> Option<(String, String)> {
    let devices = logged(
        "can't list microphones",
        DeviceEnumerator::new().and_then(|e| e.get_device_collection(Direction::Capture)),
    )?;
    for i in 0..devices.get_nbr_devices().ok()? {
        let Ok(d) = devices.get_device_at_index(i) else {
            continue;
        };
        if let Ok(name) = d.get_friendlyname()
            && name.contains("Microphone Array")
        {
            return Some((d.get_id().ok()?, name));
        }
    }
    None
}
