// SPDX-License-Identifier: Apache-2.0
//! A plain-data mirror of the parts of the PipeWire graph Boom Box cares about,
//! and the pure logic that turns it into the core's [`Device`] / [`Stream`] model.
//!
//! Deliberately free of PipeWire types so it compiles and is tested without
//! libpipewire. The PipeWire thread keeps one [`Graph`] up to date and publishes
//! clones of it.

use std::collections::{BTreeMap, BTreeSet};

use boombox_core::model::{AppId, Device, DeviceId, DeviceKind, Stream, StreamId};

pub const MEDIA_CLASS_SINK: &str = "Audio/Sink";
pub const MEDIA_CLASS_PLAYBACK: &str = "Stream/Output/Audio";
/// `node.name` prefix of Boom Box's own group sinks (combine-stream).
pub const GROUP_PREFIX: &str = "boombox.group.";
/// Property Boom Box puts on the internal streams of its group sinks.
pub const INTERNAL_PROP: &str = "boombox.internal";

pub type Props = BTreeMap<String, String>;

/// A node we track: an output device (sink) or an app's playback stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeEntry {
    /// PipeWire global id (recycled; only valid while the node exists).
    pub id: u32,
    pub props: Props,
    /// Linear per-channel volumes from the node's `Props` param.
    pub volumes: Vec<f32>,
    pub mute: bool,
    /// Playback latency from the node's `Latency` param (sinks only), once known.
    pub latency: Option<Latency>,
    /// PipeWire reports the node running: audio is flowing (a paused browser
    /// tab goes idle). Tells apart tabs that share one media session.
    pub running: bool,
}

/// The minimum playback latency a sink reports in its `Latency` param, Input
/// direction (the path from its input ports to the listener's ears). The
/// Output direction of a sink describes what sits *upstream* of it (e.g. the
/// compensation delay of a Boom Box group stream feeding it), so it is not the
/// device's own latency and is ignored.
///
/// The total is `min_ns` + `min_rate` samples + `min_quantum` graph quanta.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Latency {
    /// In graph quanta (cycles); ALSA sinks report 1.
    pub min_quantum: f32,
    /// In samples at the graph rate.
    pub min_rate: u32,
    /// In nanoseconds; Bluetooth and network sinks report their delay here.
    pub min_ns: u64,
}

/// Graph rate assumed until the `settings` metadata says otherwise.
pub const DEFAULT_CLOCK_RATE: u32 = 48_000;
/// Graph quantum (samples per cycle) assumed until the `settings` metadata says
/// otherwise. The real quantum changes with what plays, so it is an estimate.
pub const DEFAULT_CLOCK_QUANTUM: u32 = 1024;

impl Latency {
    /// Total latency in whole milliseconds at graph `rate` and `quantum`.
    pub fn ms(&self, rate: u32, quantum: u32) -> u32 {
        let rate = if rate == 0 { DEFAULT_CLOCK_RATE } else { rate };
        let quantum_samples = f64::from(self.min_quantum.max(0.0)) * f64::from(quantum);
        let samples = f64::from(self.min_rate) + if quantum_samples.is_finite() { quantum_samples } else { 0.0 };
        let total = self.min_ns as f64 / 1e6 + samples * 1000.0 / f64::from(rate);
        total.round().clamp(0.0, f64::from(u32::MAX)) as u32
    }
}

impl NodeEntry {
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    pub fn media_class(&self) -> Option<&str> {
        self.prop("media.class")
    }

    /// `object.serial` is unique for the lifetime of the PipeWire daemon.
    pub fn serial(&self) -> Option<u64> {
        self.prop("object.serial")?.parse().ok()
    }

    /// Any sink, including Boom Box's own group sinks.
    fn is_any_sink(&self) -> bool {
        self.media_class() == Some(MEDIA_CLASS_SINK)
    }

    /// One of Boom Box's group sinks.
    pub fn is_group_sink(&self) -> bool {
        self.is_any_sink() && self.prop("node.name").is_some_and(|n| n.starts_with(GROUP_PREFIX))
    }

    /// A real output device. Not our group sinks, and not PipeWire's "Dummy
    /// Output" placeholder (`auto_null`), which only exists when nothing else does.
    pub fn is_sink(&self) -> bool {
        self.is_any_sink() && !self.is_group_sink() && self.prop("node.name") != Some("auto_null")
    }

    /// The streams a group sink uses to feed its members: plumbing, not apps.
    fn is_internal(&self) -> bool {
        self.prop(INTERNAL_PROP).is_some_and(|v| v == "true" || v == "1")
            || self.prop("node.name").is_some_and(|n| n.starts_with(&format!("output.{GROUP_PREFIX}")))
    }

    /// Streams that are part of the desktop, not an app anyone plays sound
    /// with. Listing them made the UI jump: a tape and a "from" line appeared
    /// and vanished on every volume step.
    ///
    /// - Event sounds: the "volume changed" blip (COSMIC runs `pw-play
    ///   --media-role Notification <sound>` on every volume change),
    ///   notification pings, libcanberra sounds (`event.id`), anything played
    ///   from the system sounds directory.
    /// - speech-dispatcher's "dummy" output module, which keeps a silent stream
    ///   open as long as the speech service runs. (Its real voices, e.g. a
    ///   screen reader speaking through espeak-ng, are still listed.)
    fn is_system_noise(&self) -> bool {
        let role = self.prop("media.role").unwrap_or_default();
        let event_role = ["notification", "event", "alert"].iter().any(|r| role.eq_ignore_ascii_case(r));
        let system_sound = ["media.filename", "media.name"]
            .iter()
            .any(|k| self.prop(k).is_some_and(|v| v.starts_with("/usr/share/sounds/")));
        event_role
            || system_sound
            || self.prop("event.id").is_some()
            || self.prop("application.process.binary") == Some("sd_dummy")
            || self.prop("application.name") == Some("speech-dispatcher-dummy")
    }

    /// An app's playback stream.
    pub fn is_playback(&self) -> bool {
        self.media_class() == Some(MEDIA_CLASS_PLAYBACK) && !self.is_internal() && !self.is_system_noise()
    }

    pub fn channels(&self) -> usize {
        self.volumes.len().max(1)
    }
}

/// A sound card's active output route (the port in use, e.g. speakers or
/// headphones). Cards keep their real volume here: it is what the desktop's
/// volume control, the keyboard keys and `wpctl` show and change.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteEntry {
    /// `SPA_PARAM_ROUTE_index`: which route of the card.
    pub index: i32,
    /// `SPA_PARAM_ROUTE_device`: the card profile device it serves, matched
    /// against a sink's `card.profile.device`.
    pub device: i32,
    /// Linear per-channel volumes from the route's props.
    pub volumes: Vec<f32>,
    pub mute: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkEntry {
    pub output_node: u32,
    pub input_node: u32,
}

/// Everything the backend knows about the graph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub nodes: BTreeMap<u32, NodeEntry>,
    /// PipeWire `Device` objects (sound cards, Bluetooth devices) by global id.
    pub devices: BTreeMap<u32, Props>,
    /// Active output routes of each PipeWire `Device`, by its global id.
    pub routes: BTreeMap<u32, Vec<RouteEntry>>,
    pub links: BTreeMap<u32, LinkEntry>,
    /// `node.name` of the default sink, from the `default` metadata.
    pub default_sink: Option<String>,
    /// Boom Box's group sinks: group `node.name` -> member sink `node.name`s.
    pub groups: BTreeMap<String, Vec<String>>,
    /// `clock.rate` / `clock.quantum` from the `settings` metadata, if known.
    pub clock_rate: Option<u32>,
    pub clock_quantum: Option<u32>,
    /// `clock.force-rate` / `clock.force-quantum` (`pw-metadata -n settings 0
    /// clock.force-quantum 256`): when set (non-zero) they override the above.
    pub clock_force_rate: Option<u32>,
    pub clock_force_quantum: Option<u32>,
}

/// A playback stream plus what is needed to match it to a media session.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphStream {
    pub stream: Stream,
    pub node_id: u32,
    /// Audio is flowing right now (see [`NodeEntry::running`]).
    pub running: bool,
    pub pid: Option<u32>,
    /// Names to match against MPRIS players: app id, app name, binary.
    pub hints: Vec<String>,
}

impl Graph {
    /// The devices a stream linked to node `id` plays on: the sink itself, or
    /// the connected members of a group sink.
    fn devices_behind(&self, id: u32) -> Vec<DeviceId> {
        let Some(node) = self.nodes.get(&id) else { return vec![] };
        let Some(name) = node.prop("node.name") else { return vec![] };
        if node.is_sink() {
            return vec![DeviceId::new(name)];
        }
        if node.is_group_sink() {
            return self
                .groups
                .get(name)
                .into_iter()
                .flatten()
                .filter(|m| self.sink(&DeviceId::new(m.as_str())).is_some())
                .map(|m| DeviceId::new(m.as_str()))
                .collect();
        }
        vec![]
    }

    /// The sink node for a device id (`node.name`).
    /// `node.name`s of the sinks app streams are linked to right now (a group
    /// sink counts as one): what the VU meters listen to.
    pub fn busy_sinks(&self) -> BTreeSet<String> {
        self.links
            .values()
            .filter(|l| self.nodes.get(&l.output_node).is_some_and(NodeEntry::is_playback))
            .filter_map(|l| self.nodes.get(&l.input_node))
            .filter(|n| n.is_any_sink())
            .filter_map(|n| n.prop("node.name").map(str::to_owned))
            .collect()
    }

    /// The card route a sink's volume lives on, if it has one: the `Device`
    /// global id and the route. Sinks without one (Bluetooth without hardware
    /// volume, network and virtual sinks) keep their volume on the node.
    pub fn sink_route(&self, n: &NodeEntry) -> Option<(u32, &RouteEntry)> {
        let device: u32 = n.prop("device.id")?.parse().ok()?;
        let profile_device: i32 = n.prop("card.profile.device")?.parse().ok()?;
        let route = self.routes.get(&device)?.iter().find(|r| r.device == profile_device)?;
        (!route.volumes.is_empty()).then_some((device, route))
    }

    /// A sink's real volume and mute: its card route's when it has one (the
    /// node's own `channelVolumes` can then differ, e.g. a software part),
    /// otherwise the node's.
    pub fn sink_volume<'a>(&'a self, n: &'a NodeEntry) -> (&'a [f32], bool) {
        match self.sink_route(n) {
            Some((_, route)) => (&route.volumes, route.mute),
            None => (&n.volumes, n.mute),
        }
    }

    pub fn sink(&self, id: &DeviceId) -> Option<&NodeEntry> {
        self.nodes.values().find(|n| n.is_sink() && n.prop("node.name") == Some(id.as_str()))
    }

    /// The playback node for a stream id (`object.serial`).
    pub fn stream_node(&self, id: &StreamId) -> Option<&NodeEntry> {
        let serial: u64 = id.as_str().parse().ok()?;
        self.nodes.values().find(|n| n.is_playback() && n.serial() == Some(serial))
    }

    pub fn devices(&self) -> Vec<Device> {
        self.nodes
            .values()
            .filter(|n| n.is_sink())
            .filter_map(|n| {
                let name = n.prop("node.name")?;
                let card = n.prop("device.id").and_then(|d| d.parse::<u32>().ok());
                let card_props = card.and_then(|c| self.devices.get(&c));
                let kind = device_kind(&n.props, card_props);
                let rate = self.clock_force_rate.or(self.clock_rate).unwrap_or(DEFAULT_CLOCK_RATE);
                let quantum =
                    self.clock_force_quantum.or(self.clock_quantum).unwrap_or(DEFAULT_CLOCK_QUANTUM);
                // Network sinks may report only their local buffering in the
                // Latency param (e.g. an RTP/AirPlay sink without
                // process.latency.from.sess), while the speaker plays its
                // configured delay later; report whichever is larger.
                let reported = n.latency.map(|l| l.ms(rate, quantum));
                let hint =
                    if kind == DeviceKind::Network { network_latency_hint_ms(&n.props) } else { None };
                Some(Device {
                    id: DeviceId::new(name),
                    name: device_display_name(n, card_props),
                    kind,
                    connected: true,
                    is_default: self.default_sink.as_deref() == Some(name),
                    volume: level_from_linear(self.sink_volume(n).0),
                    muted: self.sink_volume(n).1,
                    bluetooth_adapter: if kind == DeviceKind::Bluetooth {
                        bluetooth_adapter(&n.props, card_props)
                    } else {
                        None
                    },
                    // Option ordering: None < Some, so this is the larger known value.
                    latency_ms: reported.max(hint),
                })
            })
            .collect()
    }

    pub fn streams(&self) -> Vec<GraphStream> {
        self.nodes
            .values()
            .filter(|n| n.is_playback())
            .filter_map(|n| {
                let serial = n.serial()?;
                let mut device_ids: Vec<DeviceId> = self
                    .links
                    .values()
                    .filter(|l| l.output_node == n.id)
                    .flat_map(|l| self.devices_behind(l.input_node))
                    .collect();
                device_ids.sort();
                device_ids.dedup();
                let app_id = app_id(&n.props);
                let app_name = app_name(&n.props);
                let mut hints = vec![app_id.0.clone(), app_name.clone()];
                if let Some(bin) = n.prop("application.process.binary") {
                    hints.push(bin.to_owned());
                }
                if let Some(id) = n.prop("application.id").or(n.prop("pipewire.access.portal.app_id"))
                {
                    hints.push(id.to_owned());
                }
                hints.dedup();
                let title = n
                    .prop("media.name")
                    .filter(|t| !is_generic_title(t, &app_name))
                    .map(str::to_owned);
                Some(GraphStream {
                    stream: Stream {
                        pinned: false,
                        id: StreamId::new(serial.to_string()),
                        app_id,
                        app_name,
                        title,
                        icon: n.prop("application.icon-name").map(str::to_owned),
                        device_ids,
                        volume: level_from_linear(&n.volumes),
                        muted: n.mute,
                        media: None,
                    },
                    node_id: n.id,
                    running: n.running,
                    pid: n.prop("application.process.id").and_then(|p| p.parse().ok()),
                    hints,
                })
            })
            .collect()
    }
}

/// Stable `node.name` for the group sink that plays on exactly `members`.
pub fn group_name(members: &[DeviceId]) -> String {
    let mut sorted: Vec<&str> = members.iter().map(DeviceId::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();
    // FNV-1a: tiny, stable across runs and platforms.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in sorted.join("\n").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{GROUP_PREFIX}{hash:016x}")
}

/// UI level 0–100 from PipeWire's linear channel volumes, using the same cubic
/// mapping as pavucontrol / wpctl. Volumes above 100 % are shown as 100.
pub fn level_from_linear(volumes: &[f32]) -> u8 {
    let max = volumes.iter().copied().fold(0.0_f32, f32::max);
    if !max.is_finite() || max <= 0.0 {
        return if volumes.is_empty() { 100 } else { 0 };
    }
    (max.cbrt() * 100.0).round().clamp(0.0, 100.0) as u8
}

/// Linear volume for a UI level 0–100.
pub fn linear_from_level(level: u8) -> f32 {
    let x = f32::from(level.min(100)) / 100.0;
    x * x * x
}

/// Stable, lowercase app identity used for saved routes.
pub fn app_id(props: &Props) -> AppId {
    let get = |k: &str| props.get(k).map(String::as_str).filter(|v| !v.is_empty());
    let raw = get("application.id")
        .or(get("pipewire.access.portal.app_id"))
        .or_else(|| get("application.process.binary").filter(|b| !is_generic_binary(b)))
        .or(get("application.name"))
        .or(get("node.name"))
        .unwrap_or("unknown");
    let mut id = raw.trim().to_lowercase();
    for suffix in ["-bin", ".bin", ".exe", "-wrapped", ".desktop"] {
        if let Some(stripped) = id.strip_suffix(suffix)
            && !stripped.is_empty()
        {
            id = stripped.to_owned();
        }
    }
    AppId(id)
}

/// Interpreters and runtimes whose binary name says nothing about the app.
fn is_generic_binary(bin: &str) -> bool {
    let b = bin.to_lowercase();
    ["python", "python3", "java", "node", "bun", "electron", "wine", "wine64", "wine64-preloader", "wine-preloader", "mono", "bash", "sh"]
        .iter()
        .any(|g| b == *g || b.starts_with(&format!("{g}.")))
}

fn app_name(props: &Props) -> String {
    let get = |k: &str| props.get(k).map(String::as_str).filter(|v| !v.trim().is_empty());
    get("application.name")
        .or(get("node.description"))
        .or(get("application.process.binary"))
        .or(get("node.name"))
        .unwrap_or("Unknown app")
        .trim()
        .to_owned()
}

fn is_generic_title(title: &str, app_name: &str) -> bool {
    let t = title.trim().to_lowercase();
    t.is_empty()
        || t == app_name.to_lowercase()
        || [
            "playback",
            "audio stream",
            "audiostream",
            "output",
            "audio",
            "sound",
            "simple directmedia layer",
            "alsa playback",
            "pulseaudio stream",
        ]
        .contains(&t.as_str())
}

fn device_display_name(node: &NodeEntry, card: Option<&Props>) -> String {
    node.prop("node.description")
        .or(node.prop("node.nick"))
        .or_else(|| card.and_then(|c| c.get("device.description")).map(String::as_str))
        .or(node.prop("node.name"))
        .unwrap_or("Unknown device")
        .to_owned()
}

/// `node.name` prefixes of PipeWire's network sinks, from the module sources
/// and the strings in the PipeWire 1.6 module binaries:
/// - `raop_sink.<host>.<ip>.<port>`: module-raop-sink, one per AirPlay speaker,
///   created by module-raop-discover (it also sets `raop.ip`, `raop.hostname`...).
/// - `tunnel.<host>.<sink>` / `tunnel.<host>`: module-pulse-tunnel as created by
///   module-zeroconf-discover for another PC's PulseAudio/PipeWire sink;
///   `tunnel-sink` is pulse-tunnel's own default.
/// - `rtp_session.<name>`: module-rtp-sink (PipeWire 1.x; older releases used
///   `rtp-sink-<pid>-<id>`) and module-rtp-session (`rtp_session.<name>.<ip>.ipvN`).
/// - `roc-sink`: module-roc-sink's default.
/// - `snapcast`: Snapcast streams (module-snapcast-discover feeds a
///   module-protocol-simple sink and tags it with `snapcast.*` props).
const NETWORK_NAME_PREFIXES: &[&str] = &[
    "raop_sink.",
    "tunnel.",
    "tunnel-sink",
    "tunnel_sink",
    "rtp_session.",
    "rtp-sink",
    "rtp_sink",
    "roc-sink",
    "roc_sink",
    "snapcast",
];

/// Property namespaces only network outputs carry (raop-sink, pulse-tunnel,
/// snapcast-discover, rtp-sink/rtp-session).
const NETWORK_PROP_PREFIXES: &[&str] = &["raop.", "tunnel.", "snapcast.", "rtp.", "sess.", "pulse.server."];

/// True for a sink that plays over the network: AirPlay (RAOP), Snapcast, a
/// tunnel to another PC, RTP / ROC. Besides names and namespaced props, every
/// one of these modules sets `node.network = true` (raop-sink, pulse-tunnel,
/// rtp-sink, rtp-session, protocol-simple).
pub fn is_network_sink(node: &Props) -> bool {
    let name = node.get("node.name").map(|n| n.to_lowercase()).unwrap_or_default();
    NETWORK_NAME_PREFIXES.iter().any(|p| name.starts_with(p))
        || node.get("node.network").is_some_and(|v| v == "true" || v == "1")
        || node.keys().any(|k| NETWORK_PROP_PREFIXES.iter().any(|p| k.starts_with(p)))
}

/// Delay props (in ms) network sinks are configured with: raop-sink's
/// `raop.latency.ms` (default 1500), the RTP `sess.latency.msec` (raop-sink,
/// rtp-sink, rtp-session) and pulse-tunnel's `pulse.latency` (default 200).
const NETWORK_LATENCY_KEYS: &[&str] = &["raop.latency.ms", "sess.latency.msec", "pulse.latency"];

/// The configured playback delay of a network sink from its props, if any.
pub fn network_latency_hint_ms(node: &Props) -> Option<u32> {
    NETWORK_LATENCY_KEYS.iter().find_map(|k| {
        let ms: f64 = node.get(*k)?.trim().parse().ok()?;
        (ms.is_finite() && ms > 0.0).then(|| ms.round().min(f64::from(u32::MAX)) as u32)
    })
}

/// The Bluetooth adapter (radio) of a bluez5 sink, e.g. `hci0`, from the card's
/// D-Bus object path `api.bluez5.path` (`/org/bluez/hci0/dev_8E_5A_...`),
/// falling back to the node's own props.
pub fn bluetooth_adapter(node: &Props, card: Option<&Props>) -> Option<String> {
    card.and_then(|c| c.get("api.bluez5.path"))
        .and_then(|p| adapter_from_path(p))
        .or_else(|| node.get("api.bluez5.path").and_then(|p| adapter_from_path(p)))
}

/// `hci0` from `/org/bluez/hci0/dev_XX_XX...`; `None` for anything else.
pub fn adapter_from_path(path: &str) -> Option<String> {
    let mut parts = path.trim().strip_prefix("/org/bluez/")?.split('/');
    let adapter = parts.next()?;
    let device = parts.next()?;
    let valid_adapter = adapter
        .strip_prefix("hci")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    (valid_adapter && device.starts_with("dev_")).then(|| adapter.to_owned())
}

/// Network / Bluetooth / USB / HDMI / wired / virtual, from node and card properties.
pub fn device_kind(node: &Props, card: Option<&Props>) -> DeviceKind {
    // Checked first: a tunnel's name embeds the remote sink's name, which may
    // say "hdmi" or "alsa_output" although nothing local is involved.
    if is_network_sink(node) {
        return DeviceKind::Network;
    }
    let get = |p: Option<&Props>, k: &str| p.and_then(|p| p.get(k)).map(|v| v.to_lowercase());
    let node = Some(node);
    let api = get(node, "device.api").or_else(|| get(card, "device.api"));
    let bus = get(card, "device.bus").or_else(|| get(node, "device.bus"));
    let name = get(node, "node.name").unwrap_or_default();
    let desc = format!(
        "{} {}",
        get(node, "node.description").unwrap_or_default(),
        get(card, "device.description").unwrap_or_default()
    );

    if api.as_deref() == Some("bluez5") || bus.as_deref() == Some("bluetooth") || name.starts_with("bluez_") {
        DeviceKind::Bluetooth
    } else if name.contains("hdmi") || name.contains("displayport") || desc.contains("hdmi") || desc.contains("displayport") {
        DeviceKind::Hdmi
    } else if bus.as_deref() == Some("usb") || name.starts_with("alsa_output.usb-") {
        DeviceKind::Usb
    } else if api.as_deref() == Some("alsa") || name.starts_with("alsa_output.") {
        DeviceKind::Wired
    } else if node.is_some_and(|n| !n.contains_key("device.id")) {
        DeviceKind::Virtual
    } else {
        DeviceKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Props {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn node(id: u32, pairs: &[(&str, &str)], volumes: Vec<f32>) -> NodeEntry {
        NodeEntry { id, props: props(pairs), volumes, ..Default::default() }
    }

    /// The graph seen on the dev machine: built-in analog + a Bluetooth headset,
    /// Firefox (two tabs) on the headset.
    fn sample() -> Graph {
        let mut g = Graph::default();
        g.devices.insert(34, props(&[("device.api", "alsa"), ("device.bus", "pci"), ("device.description", "Built-in Audio")]));
        g.devices.insert(74, props(&[
            ("device.api", "bluez5"), ("device.bus", "bluetooth"), ("device.description", "Boult Audio Airbass"),
            ("api.bluez5.path", "/org/bluez/hci0/dev_8E_5A_19_1F_A5_4B"),
        ]));
        g.nodes.insert(45, node(45, &[
            ("node.name", "alsa_output.pci-0000_00_1f.3.analog-stereo"),
            ("node.description", "Built-in Audio Analog Stereo"),
            ("object.serial", "90"), ("media.class", "Audio/Sink"), ("device.api", "alsa"), ("device.id", "34"),
        ], vec![0.857_367, 0.857_367]));
        g.nodes.insert(82, node(82, &[
            ("node.name", "bluez_output.8E_5A_19_1F_A5_4B.1"),
            ("node.description", "Boult Audio Airbass"),
            ("object.serial", "318"), ("media.class", "Audio/Sink"), ("device.api", "bluez5"), ("device.id", "74"),
        ], vec![0.216, 0.216]));
        for (id, serial, title) in [(67, "430", "Video A - YouTube"), (71, "435", "Video B - YouTube")] {
            g.nodes.insert(id, node(id, &[
                ("node.name", "Firefox"), ("object.serial", serial), ("media.class", "Stream/Output/Audio"),
                ("application.name", "Firefox"), ("application.process.id", "13019"),
                ("application.process.binary", "firefox-bin"), ("media.name", title),
            ], vec![1.218_894, 1.218_894]));
        }
        // Latency params (Input direction) as reported on the dev machine.
        g.nodes.get_mut(&45).unwrap().latency = Some(Latency { min_quantum: 1.0, min_rate: 0, min_ns: 0 });
        g.nodes.get_mut(&82).unwrap().latency = Some(Latency { min_quantum: 0.0, min_rate: 0, min_ns: 145_187_499 });
        g.links.insert(200, LinkEntry { output_node: 67, input_node: 82 });
        g.links.insert(201, LinkEntry { output_node: 67, input_node: 82 });
        g.default_sink = Some("bluez_output.8E_5A_19_1F_A5_4B.1".into());
        g
    }

    #[test]
    fn speech_dispatcher_dummy_is_not_an_app() {
        let mut g = sample();
        // As seen on the dev machine: always open, always silent.
        g.nodes.insert(91, node(91, &[
            ("node.name", "speech-dispatcher-dummy"), ("object.serial", "500"), ("media.class", "Stream/Output/Audio"),
            ("application.name", "speech-dispatcher-dummy"), ("application.process.binary", "sd_dummy"),
            ("media.name", "playback"),
        ], vec![1.0, 1.0]));
        g.links.insert(210, LinkEntry { output_node: 91, input_node: 45 });
        assert!(g.streams().iter().all(|s| s.stream.app_name != "speech-dispatcher-dummy"));
        assert!(!g.busy_sinks().contains("alsa_output.pci-0000_00_1f.3.analog-stereo"), "nothing to meter there");
        // A real voice from the same service is still an app.
        g.nodes.insert(92, node(92, &[
            ("node.name", "speech-dispatcher-espeak-ng"), ("object.serial", "501"), ("media.class", "Stream/Output/Audio"),
            ("application.name", "speech-dispatcher-espeak-ng"), ("application.process.binary", "sd_espeak-ng"),
        ], vec![1.0, 1.0]));
        assert!(g.streams().iter().any(|s| s.stream.app_name == "speech-dispatcher-espeak-ng"));
    }

    #[test]
    fn event_sounds_are_not_apps() {
        let stream = |id: u32, extra: &[(&str, &str)]| {
            let mut p = vec![
                ("node.name", "pw-play"), ("object.serial", "600"), ("media.class", "Stream/Output/Audio"),
                ("application.name", "pw-play"),
            ];
            p.extend_from_slice(extra);
            node(id, &p, vec![1.0, 1.0])
        };
        let mut g = sample();
        // COSMIC's volume-change blip, as it plays it.
        g.nodes.insert(93, stream(93, &[
            ("media.role", "Notification"),
            ("media.filename", "/usr/share/sounds/freedesktop/stereo/audio-volume-change.oga"),
            ("media.name", "/usr/share/sounds/freedesktop/stereo/audio-volume-change.oga"),
        ]));
        // A system sound without a role, and a libcanberra event.
        g.nodes.insert(94, stream(94, &[("media.name", "/usr/share/sounds/freedesktop/stereo/bell.oga"), ("media.role", "Music")]));
        g.nodes.insert(95, stream(95, &[("event.id", "message-new-instant"), ("application.name", "Chat")]));
        g.nodes.insert(96, stream(96, &[("media.role", "event")]));
        assert!(g.streams().iter().all(|s| ![93, 94, 95, 96].contains(&s.node_id)), "{:?}", g.streams().iter().map(|s| s.node_id).collect::<Vec<_>>());
        // Someone playing their own file with pw-play is still an app.
        g.nodes.insert(97, stream(97, &[("media.name", "/home/me/Music/song.flac"), ("media.role", "Music")]));
        assert!(g.streams().iter().any(|s| s.node_id == 97));
    }

    #[test]
    fn card_volume_comes_from_the_active_route() {
        let mut g = sample();
        g.nodes.get_mut(&45).unwrap().props.insert("card.profile.device".into(), "7".into());
        // As found on the dev machine: the node's own volume drifted to 0.157
        // (54) while the card's route, the real volume, stayed at 0.857 (95).
        g.nodes.get_mut(&45).unwrap().volumes = vec![0.157_464, 0.157_464];
        g.routes.insert(34, vec![
            RouteEntry { index: 2, device: 6, volumes: vec![0.1, 0.1], mute: false },
            RouteEntry { index: 3, device: 7, volumes: vec![0.857_367, 0.857_367], mute: false },
        ]);
        let builtin = &g.devices()[0];
        assert_eq!(builtin.volume, 95, "the route wins over the node");
        let (dev, route) = g.sink_route(&g.nodes[&45]).unwrap();
        assert_eq!((dev, route.index, route.device), (34, 3, 7));
        // No route for the Bluetooth sink: its node volume is the volume.
        assert!(g.sink_route(&g.nodes[&82]).is_none());
        assert_eq!(g.devices()[1].volume, 60);
    }

    #[test]
    fn busy_sinks_are_where_apps_play() {
        let g = sample();
        assert_eq!(g.busy_sinks(), BTreeSet::from(["bluez_output.8E_5A_19_1F_A5_4B.1".to_owned()]));
        // A group counts once, as the group sink, not its members.
        let g = with_group(sample());
        let busy = g.busy_sinks();
        assert_eq!(busy.len(), 2);
        assert!(busy.iter().any(|s| s.starts_with(GROUP_PREFIX)));
    }

    #[test]
    fn devices_from_real_graph() {
        let devices = sample().devices();
        assert_eq!(devices.len(), 2);
        let builtin = &devices[0];
        assert_eq!(builtin.id.as_str(), "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(builtin.name, "Built-in Audio Analog Stereo");
        assert_eq!(builtin.kind, DeviceKind::Wired);
        assert!(!builtin.is_default);
        assert_eq!(builtin.volume, 95);
        assert_eq!(builtin.bluetooth_adapter, None);
        assert_eq!(builtin.latency_ms, Some(21), "one 1024-sample quantum at 48 kHz");
        let bt = &devices[1];
        assert_eq!(bt.kind, DeviceKind::Bluetooth);
        assert!(bt.is_default);
        assert_eq!(bt.volume, 60);
        assert_eq!(bt.bluetooth_adapter.as_deref(), Some("hci0"));
        assert_eq!(bt.latency_ms, Some(145));
    }

    #[test]
    fn streams_from_real_graph() {
        let streams = sample().streams();
        assert_eq!(streams.len(), 2);
        let a = &streams[0];
        assert_eq!(a.stream.id.as_str(), "430");
        assert_eq!(a.stream.app_id.as_str(), "firefox");
        assert_eq!(a.stream.app_name, "Firefox");
        assert_eq!(a.stream.title.as_deref(), Some("Video A - YouTube"));
        assert_eq!(a.stream.device_ids, vec![DeviceId::from("bluez_output.8E_5A_19_1F_A5_4B.1")]);
        assert_eq!(a.stream.volume, 100, "boosted volume is capped at 100");
        assert_eq!(a.pid, Some(13019));
        assert!(a.hints.contains(&"firefox-bin".to_string()));
        // Second tab has no link yet.
        assert!(streams[1].stream.device_ids.is_empty());
    }

    #[test]
    fn lookups() {
        let g = sample();
        assert_eq!(g.sink(&"bluez_output.8E_5A_19_1F_A5_4B.1".into()).unwrap().id, 82);
        assert!(g.sink(&"Firefox".into()).is_none(), "streams are not sinks");
        assert_eq!(g.stream_node(&"435".into()).unwrap().id, 71);
        assert!(g.stream_node(&"90".into()).is_none(), "sinks are not streams");
        assert!(g.stream_node(&"not-a-number".into()).is_none());
    }

    #[test]
    fn volume_mapping_round_trips() {
        for level in [0u8, 1, 25, 50, 64, 99, 100] {
            assert_eq!(level_from_linear(&[linear_from_level(level)]), level);
        }
        assert_eq!(linear_from_level(200), 1.0);
        assert_eq!(level_from_linear(&[]), 100, "no Props yet: assume full");
        assert_eq!(level_from_linear(&[0.0, 0.0]), 0);
        assert_eq!(level_from_linear(&[f32::NAN]), 0);
    }

    #[test]
    fn app_ids_are_stable_and_lowercase() {
        assert_eq!(app_id(&props(&[("application.process.binary", "firefox-bin"), ("application.name", "Firefox")])).as_str(), "firefox");
        assert_eq!(app_id(&props(&[("application.process.binary", "spotify"), ("application.name", "spotify")])).as_str(), "spotify");
        assert_eq!(app_id(&props(&[("application.id", "com.spotify.Client"), ("application.process.binary", "spotify")])).as_str(), "com.spotify.client");
        assert_eq!(app_id(&props(&[("application.process.binary", "python3"), ("application.name", "Lollypop")])).as_str(), "lollypop");
        assert_eq!(app_id(&props(&[("application.process.binary", "wine64-preloader"), ("application.name", "Game.exe")])).as_str(), "game");
        assert_eq!(app_id(&props(&[])).as_str(), "unknown");
    }

    #[test]
    fn device_kinds() {
        let k = |node: &[(&str, &str)], card: Option<&[(&str, &str)]>| {
            let card = card.map(props);
            device_kind(&props(node), card.as_ref())
        };
        assert_eq!(k(&[("node.name", "bluez_output.X.1"), ("device.id", "1")], None), DeviceKind::Bluetooth);
        assert_eq!(k(&[("node.name", "alsa_output.usb-Schiit_Modi-00.analog-stereo"), ("device.api", "alsa"), ("device.id", "1")], Some(&[("device.bus", "usb")])), DeviceKind::Usb);
        assert_eq!(k(&[("node.name", "alsa_output.pci-0000_01_00.1.hdmi-stereo"), ("device.api", "alsa"), ("device.id", "1")], None), DeviceKind::Hdmi);
        assert_eq!(k(&[("node.name", "alsa_output.pci-0000_00_1f.3.analog-stereo"), ("device.api", "alsa"), ("device.id", "1")], Some(&[("device.bus", "pci")])), DeviceKind::Wired);
        assert_eq!(k(&[("node.name", "effect_output.eq")], None), DeviceKind::Virtual);
    }

    /// A Boom Box group over both sinks, as created by combine-stream.
    fn with_group(mut g: Graph) -> Graph {
        let members = vec![
            "alsa_output.pci-0000_00_1f.3.analog-stereo".to_string(),
            "bluez_output.8E_5A_19_1F_A5_4B.1".to_string(),
        ];
        let ids: Vec<DeviceId> = members.iter().map(|m| DeviceId::from(m.as_str())).collect();
        let name = group_name(&ids);
        g.groups.insert(name.clone(), members.clone());
        g.nodes.insert(159, node(159, &[("node.name", &name), ("object.serial", "900"), ("media.class", "Audio/Sink")], vec![1.0, 1.0]));
        for (id, m) in [(157u32, &members[0]), (158, &members[1])] {
            let internal = format!("output.{name}_{m}");
            g.nodes.insert(id, node(id, &[
                ("node.name", &internal), ("object.serial", &format!("9{id}")),
                ("media.class", "Stream/Output/Audio"), ("boombox.internal", "true"),
            ], vec![1.0, 1.0]));
        }
        g.links.insert(300, LinkEntry { output_node: 157, input_node: 45 });
        g.links.insert(301, LinkEntry { output_node: 158, input_node: 82 });
        // The second Firefox tab plays on the group.
        g.links.insert(302, LinkEntry { output_node: 71, input_node: 159 });
        g
    }

    #[test]
    fn groups_are_hidden_and_resolve_to_their_members() {
        let g = with_group(sample());
        assert_eq!(g.devices().len(), 2, "the group sink is not a device");
        let streams = g.streams();
        assert_eq!(streams.len(), 2, "internal group streams are not apps");
        let tab = streams.iter().find(|s| s.stream.id.as_str() == "435").unwrap();
        assert_eq!(
            tab.stream.device_ids,
            vec![
                DeviceId::from("alsa_output.pci-0000_00_1f.3.analog-stereo"),
                DeviceId::from("bluez_output.8E_5A_19_1F_A5_4B.1"),
            ]
        );
        assert!(g.sink(&DeviceId::from(group_name(&tab.stream.device_ids).as_str())).is_none());
    }

    #[test]
    fn a_group_with_a_missing_member_reports_the_rest() {
        let mut g = with_group(sample());
        g.nodes.remove(&82);
        let tab = g.streams().into_iter().find(|s| s.stream.id.as_str() == "435").unwrap();
        assert_eq!(tab.stream.device_ids, vec![DeviceId::from("alsa_output.pci-0000_00_1f.3.analog-stereo")]);
    }

    #[test]
    fn the_dummy_output_placeholder_is_not_a_device() {
        let mut g = sample();
        g.nodes.insert(500, node(500, &[("node.name", "auto_null"), ("node.description", "Dummy Output"), ("object.serial", "999"), ("media.class", "Audio/Sink")], vec![1.0]));
        assert!(g.devices().iter().all(|d| d.id.as_str() != "auto_null"));
        assert!(g.sink(&"auto_null".into()).is_none(), "nothing can be routed to it");
    }

    #[test]
    fn group_names_are_stable_and_order_independent() {
        let a = group_name(&["x".into(), "y".into()]);
        assert_eq!(a, group_name(&["y".into(), "x".into(), "x".into()]));
        assert_ne!(a, group_name(&["x".into(), "z".into()]));
        assert!(a.starts_with(GROUP_PREFIX));
    }

    #[test]
    fn generic_titles_are_dropped() {
        let mut g = sample();
        g.nodes.get_mut(&71).unwrap().props.insert("media.name".into(), "Playback".into());
        assert_eq!(g.streams()[1].stream.title, None);
    }
    #[test]
    fn network_sinks() {
        let k = |node: &[(&str, &str)]| device_kind(&props(node), None);
        // AirPlay speaker from raop-discover.
        assert_eq!(k(&[
            ("node.name", "raop_sink.Living-Room.local.192.168.1.20.7000"),
            ("node.description", "Living Room"),
            ("raop.ip", "192.168.1.20"), ("raop.hostname", "Living-Room.local"),
        ]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "raop_sink.x.10.0.0.2.5000")]), DeviceKind::Network);
        // Another PC via zeroconf-discover + pulse-tunnel; the remote name says hdmi.
        assert_eq!(k(&[
            ("node.name", "tunnel.office-pc.local.alsa_output.pci-0000_01_00.1.hdmi-stereo"),
            ("node.description", "HDMI Output on office-pc"),
        ]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "tunnel-sink")]), DeviceKind::Network);
        // RTP (1.x and older naming), ROC, Snapcast.
        assert_eq!(k(&[("node.name", "rtp_session.PipeWire RTP Stream on laptop")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "rtp-sink-1234-56")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "roc-sink")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "snapcast.kitchen")]), DeviceKind::Network);
        // Recognised by props alone, whatever the user named the node.
        assert_eq!(k(&[("node.name", "my-airplay"), ("raop.hostname", "a.local")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "custom"), ("tunnel.mode", "sink")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "custom"), ("snapcast.ip", "10.0.0.5")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "custom"), ("rtp.destination.ip", "224.0.0.56")]), DeviceKind::Network);
        assert_eq!(k(&[("node.name", "custom"), ("node.network", "true")]), DeviceKind::Network);
        // Local sinks are unaffected.
        assert_eq!(k(&[("node.name", "custom"), ("node.network", "false")]), DeviceKind::Virtual);
        assert_eq!(k(&[("node.name", "effect_output.eq")]), DeviceKind::Virtual);
        assert_eq!(k(&[("node.name", "bluez_output.X.1"), ("device.api", "bluez5"), ("device.id", "1")]), DeviceKind::Bluetooth);
        assert_eq!(k(&[("node.name", "alsa_output.pci-0000_00_1f.3.analog-stereo"), ("device.api", "alsa"), ("device.id", "1")]), DeviceKind::Wired);
    }

    #[test]
    fn network_sink_in_the_graph() {
        let mut g = sample();
        let mut airplay = node(90, &[
            ("node.name", "raop_sink.Kitchen.local.192.168.1.30.7000"), ("node.description", "Kitchen"),
            ("object.serial", "950"), ("media.class", "Audio/Sink"), ("raop.ip", "192.168.1.30"),
            ("node.network", "true"),
        ], vec![1.0, 1.0]);
        airplay.latency = Some(Latency { min_quantum: 0.0, min_rate: 0, min_ns: 2_000_000_000 });
        g.nodes.insert(90, airplay);
        let d = g.devices().into_iter().find(|d| d.name == "Kitchen").unwrap();
        assert_eq!(d.kind, DeviceKind::Network);
        assert_eq!(d.bluetooth_adapter, None);
        assert_eq!(d.latency_ms, Some(2000));
    }

    #[test]
    fn bluetooth_adapters() {
        assert_eq!(adapter_from_path("/org/bluez/hci0/dev_8E_5A_19_1F_A5_4B").as_deref(), Some("hci0"));
        assert_eq!(adapter_from_path("/org/bluez/hci12/dev_00_11_22_33_44_55/sep1").as_deref(), Some("hci12"));
        for bad in [
            "", "/", "/org/bluez", "/org/bluez/", "/org/bluez/hci0", "/org/bluez/hci0/",
            "/org/bluez/hci/dev_X", "/org/bluez/hciX/dev_X", "/org/bluez/foo/dev_X",
            "/org/bluez/hci0/fd0", "org/bluez/hci0/dev_X", "/com/example/hci0/dev_X", "hci0",
        ] {
            assert_eq!(adapter_from_path(bad), None, "{bad:?}");
        }
        let node = props(&[("node.name", "bluez_output.X.1")]);
        let card = props(&[("api.bluez5.path", "/org/bluez/hci1/dev_AA")]);
        assert_eq!(bluetooth_adapter(&node, Some(&card)).as_deref(), Some("hci1"));
        assert_eq!(bluetooth_adapter(&node, None), None);
        let node_with_path = props(&[("api.bluez5.path", "/org/bluez/hci2/dev_AA")]);
        assert_eq!(bluetooth_adapter(&node_with_path, None).as_deref(), Some("hci2"), "falls back to node props");
        let bad_card = props(&[("api.bluez5.path", "garbage")]);
        assert_eq!(bluetooth_adapter(&node_with_path, Some(&bad_card)).as_deref(), Some("hci2"));
    }

    #[test]
    fn adapter_only_for_bluetooth_devices() {
        let mut g = sample();
        // A wired card that (wrongly) carries a bluez path is still not Bluetooth.
        g.devices.get_mut(&34).unwrap().insert("api.bluez5.path".into(), "/org/bluez/hci0/dev_AA".into());
        assert_eq!(g.devices()[0].bluetooth_adapter, None);
        // A Bluetooth card without a path: unknown adapter.
        g.devices.get_mut(&74).unwrap().remove("api.bluez5.path");
        assert_eq!(g.devices()[1].bluetooth_adapter, None);
    }

    #[test]
    fn latency_computation() {
        let l = |q: f32, r: u32, ns: u64| Latency { min_quantum: q, min_rate: r, min_ns: ns };
        // Bluetooth sink on the dev machine.
        assert_eq!(l(0.0, 0, 145_187_499).ms(48_000, 1024), 145);
        // Built-in ALSA sink: one quantum.
        assert_eq!(l(1.0, 0, 0).ms(48_000, 1024), 21);
        assert_eq!(l(1.0, 0, 0).ms(48_000, 2048), 43);
        // Samples are converted at the graph rate.
        assert_eq!(l(0.0, 5496, 0).ms(48_000, 1024), 115);
        assert_eq!(l(0.0, 44_100, 0).ms(44_100, 1024), 1000);
        // Everything adds up; rounding to the nearest ms.
        assert_eq!(l(1.0, 480, 1_500_000).ms(48_000, 1024), 33);
        assert_eq!(l(0.0, 0, 0).ms(48_000, 1024), 0);
        assert_eq!(l(0.0, 0, 499_999).ms(48_000, 1024), 0);
        assert_eq!(l(0.0, 0, 500_000).ms(48_000, 1024), 1);
        // A zero rate falls back to 48 kHz instead of dividing by zero.
        assert_eq!(l(0.0, 48, 0).ms(0, 1024), 1);
        // Nonsense never panics or wraps.
        assert_eq!(l(-3.0, 0, 0).ms(48_000, 1024), 0);
        assert_eq!(l(f32::NAN, 0, 0).ms(48_000, 1024), 0);
        assert_eq!(l(0.0, 0, u64::MAX).ms(48_000, 1024), u32::MAX);
    }

    #[test]
    fn latency_uses_the_graph_clock_and_is_unknown_until_reported() {
        let mut g = sample();
        g.clock_quantum = Some(2048);
        assert_eq!(g.devices()[0].latency_ms, Some(43));
        // A forced quantum/rate wins over the configured default.
        g.clock_force_quantum = Some(256);
        assert_eq!(g.devices()[0].latency_ms, Some(5));
        g.clock_force_rate = Some(96_000);
        assert_eq!(g.devices()[0].latency_ms, Some(3));
        g.nodes.get_mut(&45).unwrap().latency = None;
        assert_eq!(g.devices()[0].latency_ms, None);
    }

    #[test]
    fn network_latency_falls_back_to_the_configured_delay() {
        let mut g = sample();
        let mut airplay = node(90, &[
            ("node.name", "raop_sink.Kitchen.local.192.168.1.30.7000"), ("node.description", "Kitchen"),
            ("object.serial", "950"), ("media.class", "Audio/Sink"), ("node.network", "true"),
            ("raop.latency.ms", "1500"), ("sess.latency.msec", "1500"),
        ], vec![1.0, 1.0]);
        let kitchen = |g: &Graph| g.devices().into_iter().find(|d| d.name == "Kitchen").unwrap().latency_ms;
        // Before any Latency param: the configured delay.
        g.nodes.insert(90, airplay.clone());
        assert_eq!(kitchen(&g), Some(1500));
        // A Latency param with only the local quantum does not hide the 1.5 s.
        airplay.latency = Some(Latency { min_quantum: 1.0, min_rate: 0, min_ns: 0 });
        g.nodes.insert(90, airplay.clone());
        assert_eq!(kitchen(&g), Some(1500));
        // One that includes it (and more) is used as is.
        airplay.latency = Some(Latency { min_quantum: 1.0, min_rate: 0, min_ns: 1_500_000_000 });
        g.nodes.insert(90, airplay);
        assert_eq!(kitchen(&g), Some(1521));
        // Local sinks never use such props.
        g.nodes.get_mut(&82).unwrap().props.insert("pulse.latency".into(), "900".into());
        assert_eq!(g.devices()[1].latency_ms, Some(145));

        let h = |pairs: &[(&str, &str)]| network_latency_hint_ms(&props(pairs));
        assert_eq!(h(&[("sess.latency.msec", "100.4")]), Some(100));
        assert_eq!(h(&[("pulse.latency", " 200 ")]), Some(200));
        assert_eq!(h(&[("raop.latency.ms", "2000"), ("sess.latency.msec", "100")]), Some(2000));
        for bad in ["", "abc", "-5", "0", "NaN", "inf"] {
            assert_eq!(h(&[("raop.latency.ms", bad)]), None, "{bad:?}");
        }
        assert_eq!(h(&[("sess.latency.msec", "1e30")]), Some(u32::MAX));
    }

    #[test]
    fn group_sinks_and_internal_streams_stay_hidden() {
        let mut g = with_group(sample());
        // Group sinks report the slowest member's latency and look virtual;
        // internal streams carry the members' names. None of it leaks out.
        g.nodes.get_mut(&159).unwrap().latency = Some(Latency { min_quantum: 0.0, min_rate: 0, min_ns: 145_187_499 });
        g.nodes.get_mut(&159).unwrap().props.insert("node.virtual".into(), "true".into());
        let devices = g.devices();
        assert_eq!(devices.len(), 2);
        assert!(devices.iter().all(|d| !d.id.as_str().starts_with(GROUP_PREFIX)));
        assert!(devices.iter().all(|d| d.kind != DeviceKind::Network));
        assert!(g.streams().iter().all(|s| !s.stream.app_name.starts_with("output.")));
        assert_eq!(g.streams().len(), 2);
    }
}
