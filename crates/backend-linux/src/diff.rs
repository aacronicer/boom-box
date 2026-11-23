// SPDX-License-Identifier: Apache-2.0
//! Turns successive graph snapshots into [`BackendEvent`]s by diffing the
//! derived device/stream model. Pure and tested without PipeWire.

use std::collections::BTreeMap;

use boombox_core::BackendEvent;
use boombox_core::model::{Device, DeviceId, MediaInfo, Stream, StreamId};

use crate::graph::{Graph, GraphStream};

/// The model as the core sees it: devices and streams with media merged in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub devices: BTreeMap<DeviceId, Device>,
    pub streams: BTreeMap<StreamId, Stream>,
    /// Matching info for each stream (pid, name hints, node id).
    pub meta: BTreeMap<StreamId, GraphStream>,
}

impl Model {
    /// Builds the model from a graph; `media` looks up now-playing info for a stream.
    pub fn build(graph: &Graph, media: impl Fn(&GraphStream) -> Option<MediaInfo>) -> Self {
        let devices = graph.devices().into_iter().map(|d| (d.id.clone(), d)).collect();
        let mut streams = BTreeMap::new();
        let mut meta = BTreeMap::new();
        for gs in graph.streams() {
            let mut stream = gs.stream.clone();
            stream.media = media(&gs);
            streams.insert(stream.id.clone(), stream);
            meta.insert(gs.stream.id.clone(), gs);
        }
        Self { devices, streams, meta }
    }

    /// Events that take `old` to `new`, in an order the engine handles well:
    /// devices appear first, streams change, devices disappear last.
    pub fn diff(old: &Model, new: &Model) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        for (id, d) in &new.devices {
            match old.devices.get(id) {
                None => events.push(BackendEvent::DeviceAdded(d.clone())),
                Some(o) if o != d => events.push(BackendEvent::DeviceChanged(d.clone())),
                Some(_) => {}
            }
        }
        for id in old.streams.keys() {
            if !new.streams.contains_key(id) {
                events.push(BackendEvent::StreamRemoved(id.clone()));
            }
        }
        for (id, s) in &new.streams {
            match old.streams.get(id) {
                None => events.push(BackendEvent::StreamAdded(s.clone())),
                Some(o) if o != s => events.push(BackendEvent::StreamChanged(s.clone())),
                Some(_) => {}
            }
        }
        for id in old.devices.keys() {
            if !new.devices.contains_key(id) {
                events.push(BackendEvent::DeviceRemoved(id.clone()));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{LinkEntry, NodeEntry};

    fn node(id: u32, pairs: &[(&str, &str)]) -> NodeEntry {
        NodeEntry {
            id,
            props: pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            volumes: vec![1.0, 1.0],
            mute: false,
            latency: None,
        }
    }

    fn sink(id: u32, name: &str, serial: &str) -> NodeEntry {
        node(id, &[("node.name", name), ("object.serial", serial), ("media.class", "Audio/Sink"), ("device.api", "alsa")])
    }

    fn graph() -> Graph {
        let mut g = Graph::default();
        g.nodes.insert(1, sink(1, "alsa_output.a", "10"));
        g.nodes.insert(2, sink(2, "bluez_output.b", "11"));
        g.nodes.insert(3, node(3, &[("object.serial", "12"), ("media.class", "Stream/Output/Audio"), ("application.name", "Spotify"), ("application.process.id", "42")]));
        g.links.insert(9, LinkEntry { output_node: 3, input_node: 1 });
        g
    }

    #[test]
    fn first_build_adds_everything() {
        let new = Model::build(&graph(), |_| None);
        let ev = Model::diff(&Model::default(), &new);
        assert_eq!(ev.len(), 3);
        assert!(matches!(&ev[0], BackendEvent::DeviceAdded(d) if d.id.as_str() == "alsa_output.a"));
        assert!(matches!(&ev[2], BackendEvent::StreamAdded(s) if s.id.as_str() == "12"));
        assert_eq!(new.meta[&StreamId::from("12")].pid, Some(42));
    }

    #[test]
    fn unchanged_graph_has_no_events() {
        let a = Model::build(&graph(), |_| None);
        let b = Model::build(&graph(), |_| None);
        assert!(Model::diff(&a, &b).is_empty());
    }

    #[test]
    fn relink_is_a_stream_change() {
        let old = Model::build(&graph(), |_| None);
        let mut g = graph();
        g.links.get_mut(&9).unwrap().input_node = 2;
        let ev = Model::diff(&old, &Model::build(&g, |_| None));
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0], BackendEvent::StreamChanged(s) if s.device_ids == vec![DeviceId::from("bluez_output.b")]));
    }

    #[test]
    fn device_unplug_unlinks_stream_then_removes_device() {
        let old = Model::build(&graph(), |_| None);
        let mut g = graph();
        g.nodes.remove(&1);
        g.links.clear();
        let ev = Model::diff(&old, &Model::build(&g, |_| None));
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[0], BackendEvent::StreamChanged(s) if s.device_ids.is_empty()));
        assert!(matches!(&ev[1], BackendEvent::DeviceRemoved(d) if d.as_str() == "alsa_output.a"));
    }

    #[test]
    fn media_is_merged() {
        let m = Model::build(&graph(), |gs| {
            (gs.pid == Some(42)).then(|| boombox_core::mock::media("Song", "Artist", true))
        });
        assert_eq!(m.streams[&StreamId::from("12")].media.as_ref().unwrap().title.as_deref(), Some("Song"));
    }
}
