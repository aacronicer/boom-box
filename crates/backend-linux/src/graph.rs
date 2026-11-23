// SPDX-License-Identifier: Apache-2.0
//! A plain-data mirror of the parts of the PipeWire graph Boom Box cares about,
//! and the pure logic that turns it into the core's [`Device`] / [`Stream`] model.
//!
//! Deliberately free of PipeWire types so it compiles and is tested without
//! libpipewire. The PipeWire thread keeps one [`Graph`] up to date and publishes
//! clones of it.

use std::collections::BTreeMap;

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

    /// A real output device.
    pub fn is_sink(&self) -> bool {
        self.is_any_sink() && !self.is_group_sink()
    }

    /// The streams a group sink uses to feed its members: plumbing, not apps.
    fn is_internal(&self) -> bool {
        self.prop(INTERNAL_PROP).is_some_and(|v| v == "true" || v == "1")
            || self.prop("node.name").is_some_and(|n| n.starts_with(&format!("output.{GROUP_PREFIX}")))
    }

    /// An app's playback stream.
    pub fn is_playback(&self) -> bool {
        self.media_class() == Some(MEDIA_CLASS_PLAYBACK) && !self.is_internal()
    }

    pub fn channels(&self) -> usize {
        self.volumes.len().max(1)
    }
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
    pub links: BTreeMap<u32, LinkEntry>,
    /// `node.name` of the default sink, from the `default` metadata.
    pub default_sink: Option<String>,
    /// Boom Box's group sinks: group `node.name` -> member sink `node.name`s.
    pub groups: BTreeMap<String, Vec<String>>,
}

/// A playback stream plus what is needed to match it to a media session.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphStream {
    pub stream: Stream,
    pub node_id: u32,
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
                Some(Device {
                    id: DeviceId::new(name),
                    name: device_display_name(n, card_props),
                    kind: device_kind(&n.props, card_props),
                    connected: true,
                    is_default: self.default_sink.as_deref() == Some(name),
                    volume: level_from_linear(&n.volumes),
                    muted: n.mute,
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

/// Bluetooth / USB / HDMI / wired / virtual, from node and card properties.
pub fn device_kind(node: &Props, card: Option<&Props>) -> DeviceKind {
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
        NodeEntry { id, props: props(pairs), volumes, mute: false }
    }

    /// The graph seen on the dev machine: built-in analog + a Bluetooth headset,
    /// Firefox (two tabs) on the headset.
    fn sample() -> Graph {
        let mut g = Graph::default();
        g.devices.insert(34, props(&[("device.api", "alsa"), ("device.bus", "pci"), ("device.description", "Built-in Audio")]));
        g.devices.insert(74, props(&[("device.api", "bluez5"), ("device.bus", "bluetooth"), ("device.description", "Boult Audio Airbass")]));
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
        g.links.insert(200, LinkEntry { output_node: 67, input_node: 82 });
        g.links.insert(201, LinkEntry { output_node: 67, input_node: 82 });
        g.default_sink = Some("bluez_output.8E_5A_19_1F_A5_4B.1".into());
        g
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
        let bt = &devices[1];
        assert_eq!(bt.kind, DeviceKind::Bluetooth);
        assert!(bt.is_default);
        assert_eq!(bt.volume, 60);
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
}
