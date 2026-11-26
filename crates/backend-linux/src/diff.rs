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
    /// Builds the model from a graph. `media` finds the media session (its
    /// key, e.g. the MPRIS bus name, and its info) for a stream.
    ///
    /// A browser has one media session for all its tabs but one stream per
    /// tab. The session's info then goes to the one tab it describes (see
    /// [`session_owner`]); the other tabs keep their own titles and get no
    /// media controls, which would drive the wrong tab.
    pub fn build(graph: &Graph, media: impl Fn(&GraphStream) -> Option<(String, MediaInfo)>) -> Self {
        let devices = graph.devices().into_iter().map(|d| (d.id.clone(), d)).collect();
        let found: Vec<(GraphStream, Option<(String, MediaInfo)>)> =
            graph.streams().into_iter().map(|gs| { let m = media(&gs); (gs, m) }).collect();
        let mut sharing: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, (_, m)) in found.iter().enumerate() {
            if let Some((key, _)) = m {
                sharing.entry(key.as_str()).or_default().push(i);
            }
        }
        let mut owner_of: BTreeMap<usize, bool> = BTreeMap::new();
        for group in sharing.values() {
            let owner = if group.len() == 1 {
                Some(group[0])
            } else {
                let media = &found[group[0]].1.as_ref().expect("grouped by media").1;
                session_owner(group.iter().map(|&i| (i, &found[i].0)), media)
            };
            for &i in group {
                owner_of.insert(i, Some(i) == owner);
            }
        }
        let mut streams = BTreeMap::new();
        let mut meta = BTreeMap::new();
        for (i, (gs, m)) in found.into_iter().enumerate() {
            let mut stream = gs.stream.clone();
            stream.media = m.filter(|_| owner_of.get(&i) == Some(&true)).map(|(_, info)| info);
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

/// "(584) Afsana - Niyam - YouTube" → "afsana - niyam - youtube": lower case,
/// single spaces, no unread-count prefix.
fn normalize_title(t: &str) -> String {
    let t = t.trim();
    let t = match t.strip_prefix('(').and_then(|r| r.split_once(") ")) {
        Some((count, rest)) if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) => rest,
        _ => t,
    };
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Whether a tab's title is about this media: one contains the other
/// ("Song - Artist - YouTube" and "Song - Artist").
pub fn titles_match(tab: Option<&str>, media: Option<&str>) -> bool {
    let (Some(tab), Some(media)) = (tab, media) else { return false };
    let (tab, media) = (normalize_title(tab), normalize_title(media));
    media.chars().count() >= 3 && (tab.contains(&media) || (tab.chars().count() >= 3 && media.contains(&tab)))
}

/// Which of several streams sharing one media session it describes: the one
/// whose title matches, else the only one playing; `None` if it can't be told.
pub fn session_owner<'a>(candidates: impl Iterator<Item = (usize, &'a GraphStream)>, media: &MediaInfo) -> Option<usize> {
    let candidates: Vec<(usize, &GraphStream)> = candidates.collect();
    let by_title: Vec<(usize, &GraphStream)> = candidates
        .iter()
        .copied()
        .filter(|(_, gs)| titles_match(gs.stream.title.as_deref(), media.title.as_deref()))
        .collect();
    if let [(i, _)] = by_title.as_slice() {
        return Some(*i);
    }
    let pool = if by_title.is_empty() { &candidates } else { &by_title };
    match pool.iter().filter(|(_, gs)| gs.running).collect::<Vec<_>>().as_slice() {
        [(i, _)] => Some(*i),
        _ => None,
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
            ..Default::default()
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
            (gs.pid == Some(42)).then(|| ("spotify".to_owned(), boombox_core::mock::media("Song", "Artist", true)))
        });
        assert_eq!(m.streams[&StreamId::from("12")].media.as_ref().unwrap().title.as_deref(), Some("Song"));
    }

    /// Two Firefox tabs, one MPRIS session (as on the dev machine).
    fn two_tabs(a_running: bool, b_running: bool) -> Graph {
        let mut g = graph();
        for (id, serial, title, running) in [
            (5u32, "20", "(584) Afsana - Niyam - YouTube", a_running),
            (6, "21", "Lo-fi beats to relax to - YouTube", b_running),
        ] {
            let mut n = node(id, &[
                ("object.serial", serial), ("media.class", "Stream/Output/Audio"),
                ("application.name", "Firefox"), ("application.process.id", "77"), ("media.name", title),
            ]);
            n.running = running;
            g.nodes.insert(id, n);
            g.links.insert(id + 100, LinkEntry { output_node: id, input_node: 1 });
        }
        g
    }

    fn firefox_session(title: &str) -> impl Fn(&GraphStream) -> Option<(String, MediaInfo)> + '_ {
        move |gs| (gs.pid == Some(77)).then(|| ("org.mpris.MediaPlayer2.firefox.instance_1_77".to_owned(), boombox_core::mock::media(title, "", true)))
    }

    #[test]
    fn a_browser_session_goes_to_the_tab_it_describes() {
        let m = Model::build(&two_tabs(true, true), firefox_session("Afsana - Niyam"));
        let (a, b) = (&m.streams[&StreamId::from("20")], &m.streams[&StreamId::from("21")]);
        assert_eq!(a.media.as_ref().and_then(|m| m.title.as_deref()), Some("Afsana - Niyam"));
        assert_eq!(b.media, None, "the other tab gets no media (and no controls)");
        assert_eq!(b.title.as_deref(), Some("Lo-fi beats to relax to - YouTube"), "but keeps its own title");
    }

    #[test]
    fn otherwise_the_only_playing_tab_gets_it() {
        // Titles that don't match (e.g. Chrome's generic "Playback").
        let m = Model::build(&two_tabs(false, true), firefox_session("Something else"));
        assert!(m.streams[&StreamId::from("21")].media.is_some());
        assert!(m.streams[&StreamId::from("20")].media.is_none());
        // Both playing and no title match: nobody, rather than the wrong tab.
        let m = Model::build(&two_tabs(true, true), firefox_session("Something else"));
        assert!(m.streams.values().filter(|s| s.app_name == "Firefox").all(|s| s.media.is_none()));
    }

    #[test]
    fn title_matching() {
        assert!(titles_match(Some("(584) Afsana - Niyam - YouTube"), Some("Afsana - Niyam")));
        assert!(titles_match(Some("Midnight City"), Some("  midnight   city ")));
        assert!(!titles_match(Some("Lo-fi beats - YouTube"), Some("Afsana - Niyam")));
        assert!(!titles_match(Some("x"), Some("ab")), "too short to mean anything");
        assert!(!titles_match(None, Some("Song")));
    }
}
