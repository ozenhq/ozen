//! The Windows audio devices the recorder asks about: the defaults, their names and the built-in microphone array.
use wasapi::{Device, DeviceEnumerator, Direction};

pub fn default_device(dir: Direction) -> Option<Device> {
    DeviceEnumerator::new().ok()?.get_default_device(dir).ok()
}

pub fn default_id(dir: Direction) -> Option<String> {
    default_device(dir)?.get_id().ok()
}

/// The friendly name of the input `id`, or of the default input when `id` is None.
pub fn input_name(id: Option<&str>) -> String {
    let dev = match id {
        Some(id) => DeviceEnumerator::new()
            .ok()
            .and_then(|e| e.get_device(id).ok()),
        None => default_device(Direction::Capture),
    };
    dev.and_then(|d| d.get_friendlyname().ok())
        .unwrap_or_else(|| "the input device".into())
}

/// The first input named like the Windows microphone array (the built-in mic on most laptops): (id, name).
pub fn array_mic() -> Option<(String, String)> {
    let devices = DeviceEnumerator::new()
        .ok()?
        .get_device_collection(Direction::Capture)
        .ok()?;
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
