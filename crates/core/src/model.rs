// SPDX-License-Identifier: Apache-2.0
//! The device and stream model shared by the engine, the backends and every client.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[ts(export)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s)
            }
        }
    };
}

id_type!(
    /// Stable identifier of an output device that survives reconnects
    /// (Linux: the PipeWire `node.name`, e.g. `bluez_output.8E_5A_19_1F_A5_4B.1`).
    DeviceId
);
id_type!(
    /// Identifier of one live audio stream. Only valid while the stream exists
    /// (Linux: the PipeWire `object.serial`).
    StreamId
);
id_type!(
    /// Stable identity of an application, used to key saved routes
    /// (e.g. `spotify`, `firefox`). Lowercase.
    AppId
);

/// What kind of output a device is. Drives the icon and the Bluetooth warnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DeviceKind {
    Bluetooth,
    Wired,
    Usb,
    Hdmi,
    /// A speaker reached over the network (AirPlay, Snapcast, another PC...).
    Network,
    Virtual,
    Other,
}

/// An output device. The engine also keeps devices it has seen before but that
/// are not connected right now, so routes can target them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Device {
    pub id: DeviceId,
    /// Human-readable name, e.g. "Boult Audio Airbass".
    pub name: String,
    pub kind: DeviceKind,
    pub connected: bool,
    /// True if this is the OS default output.
    pub is_default: bool,
    /// Volume 0–100.
    pub volume: u8,
    pub muted: bool,
    /// Bluetooth devices: the adapter (radio) they use, e.g. `hci0`. Devices on
    /// the same adapter share its airtime and may stutter when used together.
    pub bluetooth_adapter: Option<String>,
    /// How far behind this device plays, as reported by the OS, in ms.
    /// Wi-Fi speakers are typically 1–2 s; `None` if unknown.
    pub latency_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
}

/// Now-playing info from the OS media session (Linux: MPRIS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MediaInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// `http(s)://` or `data:` URL. `file://` URLs are not reachable from a phone,
    /// so backends should drop them or convert them.
    pub artwork_url: Option<String>,
    pub state: PlaybackState,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

/// One app's live audio stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Stream {
    pub id: StreamId,
    pub app_id: AppId,
    /// Display name of the app, e.g. "Firefox".
    pub app_name: String,
    /// The stream's own title if the app sets one (e.g. a browser tab title).
    pub title: Option<String>,
    /// freedesktop icon name, if known.
    pub icon: Option<String>,
    /// The devices the stream is playing on right now, sorted. Several when it
    /// plays on a group; empty while unlinked.
    pub device_ids: Vec<DeviceId>,
    /// Volume 0–100.
    pub volume: u8,
    pub muted: bool,
    pub media: Option<MediaInfo>,
    /// Routed on its own ("only this tab"), apart from its app's saved route.
    /// Set by the engine; backends always report `false`. Ends with the stream.
    pub pinned: bool,
}

/// A saved per-app route: "when `app_id` plays, send it to `device_ids`"
/// (all of them at once, kept in sync, when there are several).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SavedRoute {
    pub app_id: AppId,
    pub app_name: String,
    /// One or more devices, sorted.
    pub device_ids: Vec<DeviceId>,
    /// Volume 0–100 to apply with the route; `None` keeps the stream's own volume.
    pub volume: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MediaAction {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
}

/// How loud everything playing is right now, per side: 0 = silence (−60 dBFS
/// or quieter), 100 = full scale (0 dBFS), linear in dB in between. RMS over
/// ~50 ms, the way an analogue VU meter averages. Drives the VU needles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Levels {
    pub left: u8,
    pub right: u8,
}

/// The floor of the [`Levels`] scale.
pub const LEVELS_FLOOR_DB: f32 = -60.0;

impl Levels {
    pub const SILENT: Levels = Levels { left: 0, right: 0 };

    /// From linear RMS amplitudes (1.0 = full scale).
    pub fn from_rms(left: f32, right: f32) -> Levels {
        Levels { left: level_from_rms(left), right: level_from_rms(right) }
    }
}

/// Linear RMS amplitude → 0–100 on the [`Levels`] scale.
pub fn level_from_rms(rms: f32) -> u8 {
    if !rms.is_finite() || rms <= 0.0 {
        return 0;
    }
    let db = 20.0 * rms.log10();
    (((db - LEVELS_FLOOR_DB) / -LEVELS_FLOOR_DB) * 100.0).round().clamp(0.0, 100.0) as u8
}

/// A title as a comparable key: "(584) Song - YouTube" → "song - youtube".
/// Lower case, single spaces, no unread-count prefix (YouTube's "(584)").
pub fn title_key(t: &str) -> String {
    let t = t.trim();
    let t = match t.strip_prefix('(').and_then(|r| r.split_once(") ")) {
        Some((count, rest)) if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) => rest,
        _ => t,
    };
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Sorted, without duplicates: the canonical form of a device set.
pub fn normalize_devices(mut ids: Vec<DeviceId>) -> Vec<DeviceId> {
    ids.sort();
    ids.dedup();
    ids
}

/// Device ids starting with this are Boom Box's own internal outputs (e.g. the
/// Linux backend's multi-device group sinks), never real devices: backends
/// don't report them, and the engine never remembers them.
pub const INTERNAL_DEVICE_PREFIX: &str = "boombox.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_linear_in_db() {
        assert_eq!(level_from_rms(0.0), 0);
        assert_eq!(level_from_rms(f32::NAN), 0);
        assert_eq!(level_from_rms(1.0), 100);
        assert_eq!(level_from_rms(2.0), 100, "clipping stays at the top");
        assert_eq!(level_from_rms(0.001), 0, "-60 dBFS is the floor");
        assert_eq!(level_from_rms(0.1), 67, "-20 dBFS");
        assert_eq!(level_from_rms(0.5), 90, "-6 dBFS");
    }
}

/// Clamps a volume level to 0–100.
pub fn clamp_level(level: u8) -> u8 {
    level.min(100)
}
