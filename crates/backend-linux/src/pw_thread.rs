// SPDX-License-Identifier: Apache-2.0
//! The PipeWire thread. PipeWire proxies are `!Send`, so one dedicated thread
//! owns the connection, keeps a [`Graph`] mirror up to date from registry and
//! proxy events, publishes snapshots over a `watch` channel, and executes
//! commands sent from the async side through a `pipewire::channel`.
//!
//! Routing never creates links by hand: it sets the stream's `target.object`
//! in the `default` metadata (what `pactl move-sink-input` does), so WirePlumber
//! relinks the stream and its policy does not fight us.
//!
//! To play a stream on several devices at once, the thread loads a
//! combine-stream module into this process: a "group" sink that feeds every
//! member sink, with latency compensation so they stay in sync. The stream is
//! then targeted at the group. A member that disappears is dropped by
//! combine-stream and re-added when it returns. Groups are unloaded when no
//! stream uses them, and vanish with the process.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::rc::Rc;

use pipewire as pw;
use pw::device::{Device as PwDevice, DeviceChangeMask, DeviceListener};
use pw::metadata::{Metadata, MetadataListener};
use pw::node::{Node, NodeChangeMask, NodeListener};
use pw::spa::param::ParamType;
use pw::spa::pod::deserialize::PodDeserializer;
use pw::spa::pod::serialize::PodSerializer;
use pw::spa::pod::{Object, Pod, Property, PropertyFlags, Value, ValueArray};
use pw::spa::utils::SpaTypes;
use pw::spa::utils::dict::DictRef;
use pw::types::ObjectType;
use tokio::sync::{oneshot, watch};
use tracing::{debug, info, warn};

use crate::graph::{
    Graph, INTERNAL_PROP, LinkEntry, MEDIA_CLASS_PLAYBACK, MEDIA_CLASS_SINK, NodeEntry, Props,
    group_name,
};
use crate::pw_module::Module;
use boombox_core::model::DeviceId;

/// Where a stream should play.
#[derive(Debug)]
pub enum Target {
    /// One device, by its sink's `object.serial`.
    Sink { serial: u64 },
    /// Several devices at once: member sinks as (`node.name`, description).
    Group { members: Vec<(String, String)> },
    /// Let the session manager decide (default device).
    Clear,
}

/// Requests from the async side, executed on the PipeWire thread.
#[derive(Debug)]
pub enum Cmd {
    SetTarget { stream_node: u32, target: Target },
    /// Set every channel of a node to the same linear volume.
    SetVolume { node: u32, channels: usize, linear: f32 },
    Quit,
}

pub struct PwThread {
    pub cmd: pw::channel::Sender<Cmd>,
}

/// Starts the thread. `ready` fires once the initial graph is complete
/// (after the first core sync round trip), or with the connection error.
pub fn spawn(
    graph_tx: watch::Sender<Graph>,
    ready: oneshot::Sender<Result<(), String>>,
) -> std::io::Result<PwThread> {
    let (cmd, cmd_rx) = pw::channel::channel::<Cmd>();
    std::thread::Builder::new().name("boombox-pipewire".into()).spawn(move || {
        let ready = Rc::new(RefCell::new(Some(ready)));
        if let Err(e) = run(cmd_rx, graph_tx, ready.clone()) {
            warn!("PipeWire thread failed: {e}");
            if let Some(tx) = ready.borrow_mut().take() {
                let _ = tx.send(Err(e.to_string()));
            }
        }
        info!("PipeWire thread stopped");
    })?;
    Ok(PwThread { cmd })
}

/// A loaded group sink and the stream nodes targeting it.
struct Group {
    _module: Module,
    streams: HashSet<u32>,
}

/// Proxies must stay alive to keep receiving their events.
#[derive(Default)]
struct State {
    graph: Graph,
    nodes: HashMap<u32, (Node, NodeListener)>,
    devices: HashMap<u32, (PwDevice, DeviceListener)>,
    metadata: Option<(u32, Metadata, MetadataListener)>,
    groups: HashMap<String, Group>,
    /// Set once the initial sync completed; before that we don't publish.
    initialized: bool,
}

type Shared = Rc<RefCell<State>>;

fn dict_to_props(dict: &DictRef) -> Props {
    dict.iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

fn publish(state: &Shared, tx: &watch::Sender<Graph>) {
    let st = state.borrow();
    if st.initialized {
        let graph = st.graph.clone();
        tx.send_if_modified(|current| {
            if *current == graph {
                false
            } else {
                *current = graph;
                true
            }
        });
    }
}

/// Reads `channelVolumes` and `mute` from a `Props` param pod.
fn parse_props(pod: &Pod) -> Option<(Option<Vec<f32>>, Option<bool>)> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(obj) = value else { return None };
    let mut volumes = None;
    let mut mute = None;
    for p in obj.properties {
        match (p.key, p.value) {
            (pw::spa::sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                volumes = Some(v);
            }
            (pw::spa::sys::SPA_PROP_mute, Value::Bool(b)) => mute = Some(b),
            _ => {}
        }
    }
    Some((volumes, mute))
}

fn volume_pod(channels: usize, linear: f32) -> Option<Vec<u8>> {
    let obj = Object {
        type_: SpaTypes::ObjectParamProps.as_raw(),
        id: ParamType::Props.as_raw(),
        properties: vec![Property {
            key: pw::spa::sys::SPA_PROP_channelVolumes,
            flags: PropertyFlags::empty(),
            value: Value::ValueArray(ValueArray::Float(vec![linear; channels.max(1)])),
        }],
    };
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj))
        .ok()
        .map(|(cursor, _)| cursor.into_inner())
}

/// A quoted SPA-JSON string.
fn spa_str(s: &str) -> String {
    let escaped: String = s
        .chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| match c {
            '"' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

/// combine-stream arguments for a group sink over `members`.
fn group_args(name: &str, members: &[(String, String)]) -> String {
    let description = format!(
        "Boom Box: {}",
        members.iter().map(|(_, d)| d.as_str()).collect::<Vec<_>>().join(" + ")
    );
    let matches: String =
        members.iter().map(|(n, _)| format!("{{ node.name = {} }} ", spa_str(n))).collect();
    format!(
        "{{ node.name = {name} node.description = {desc} combine.mode = sink \
         combine.latency-compensate = true \
         combine.props = {{ audio.position = [ FL FR ] }} \
         stream.props = {{ {INTERNAL_PROP} = true }} \
         stream.rules = [ {{ matches = [ {matches}] actions = {{ create-stream = {{ }} }} }} ] }}",
        name = spa_str(name),
        desc = spa_str(&description),
    )
}

/// Drops `stream_node` from every group except `keep`; returns the groups that
/// are now unused (to be dropped by the caller, outside any borrow).
fn release_stream(state: &mut State, stream_node: u32, keep: Option<&str>) -> Vec<Group> {
    for (name, g) in state.groups.iter_mut() {
        if Some(name.as_str()) != keep {
            g.streams.remove(&stream_node);
        }
    }
    let unused: Vec<String> = state
        .groups
        .iter()
        .filter(|(name, g)| g.streams.is_empty() && Some(name.as_str()) != keep)
        .map(|(name, _)| name.clone())
        .collect();
    unused
        .into_iter()
        .filter_map(|name| {
            state.graph.groups.remove(&name);
            debug!(group = %name, "unloading unused group");
            state.groups.remove(&name)
        })
        .collect()
}

/// `{"name":"bluez_output.X"}` from the `default.audio.sink` metadata value.
fn parse_default_sink(value: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Named {
        name: String,
    }
    serde_json::from_str::<Named>(value).ok().map(|n| n.name)
}

fn run(
    cmd_rx: pw::channel::Receiver<Cmd>,
    graph_tx: watch::Sender<Graph>,
    ready: Rc<RefCell<Option<oneshot::Sender<Result<(), String>>>>>,
) -> Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let state: Shared = Rc::new(RefCell::new(State::default()));
    let graph_tx = Rc::new(graph_tx);

    // ---- registry: objects appearing and disappearing ----
    let registry_weak = registry.downgrade();
    let st = state.clone();
    let tx = graph_tx.clone();
    let _registry_listener = registry
        .add_listener_local()
        .global(move |obj| {
            let Some(registry) = registry_weak.upgrade() else { return };
            let props = obj.props.map(dict_to_props).unwrap_or_default();
            match obj.type_ {
                ObjectType::Node => {
                    let class = props.get("media.class").map(String::as_str);
                    if !matches!(class, Some(MEDIA_CLASS_SINK | MEDIA_CLASS_PLAYBACK)) {
                        return;
                    }
                    let node: Node = match registry.bind(obj) {
                        Ok(n) => n,
                        Err(e) => return warn!(id = obj.id, "bind node: {e}"),
                    };
                    let id = obj.id;
                    let (st_info, tx_info) = (st.clone(), tx.clone());
                    let (st_param, tx_param) = (st.clone(), tx.clone());
                    let listener = node
                        .add_listener_local()
                        .info(move |info| {
                            // Info events carry props only when PROPS is in the
                            // change mask; otherwise the dict is empty, so never
                            // replace — merge, and only when props changed.
                            if !info.change_mask().contains(NodeChangeMask::PROPS) {
                                return;
                            }
                            if let Some(dict) = info.props() {
                                if let Some(n) = st_info.borrow_mut().graph.nodes.get_mut(&id) {
                                    n.props.extend(dict_to_props(dict));
                                }
                                publish(&st_info, &tx_info);
                            }
                        })
                        .param(move |_seq, kind, _index, _next, pod| {
                            if kind != ParamType::Props {
                                return;
                            }
                            let Some((volumes, mute)) = pod.and_then(parse_props) else { return };
                            {
                                let mut s = st_param.borrow_mut();
                                let Some(n) = s.graph.nodes.get_mut(&id) else { return };
                                // Nodes report several Props objects; only the one
                                // carrying channelVolumes is the volume we want.
                                let Some(volumes) = volumes else { return };
                                n.volumes = volumes;
                                if let Some(m) = mute {
                                    n.mute = m;
                                }
                            }
                            publish(&st_param, &tx_param);
                        })
                        .register();
                    node.subscribe_params(&[ParamType::Props]);
                    let mut s = st.borrow_mut();
                    s.graph.nodes.insert(id, NodeEntry { id, props, volumes: Vec::new(), mute: false });
                    s.nodes.insert(id, (node, listener));
                }
                ObjectType::Device => {
                    let device: PwDevice = match registry.bind(obj) {
                        Ok(d) => d,
                        Err(e) => return warn!(id = obj.id, "bind device: {e}"),
                    };
                    let id = obj.id;
                    let (st_info, tx_info) = (st.clone(), tx.clone());
                    let listener = device
                        .add_listener_local()
                        .info(move |info| {
                            if !info.change_mask().contains(DeviceChangeMask::PROPS) {
                                return;
                            }
                            if let Some(dict) = info.props() {
                                st_info.borrow_mut().graph.devices.entry(id).or_default().extend(dict_to_props(dict));
                                publish(&st_info, &tx_info);
                            }
                        })
                        .register();
                    let mut s = st.borrow_mut();
                    s.graph.devices.insert(id, props);
                    s.devices.insert(id, (device, listener));
                }
                ObjectType::Link => {
                    let parse = |k: &str| props.get(k).and_then(|v| v.parse::<u32>().ok());
                    if let (Some(output_node), Some(input_node)) =
                        (parse("link.output.node"), parse("link.input.node"))
                    {
                        st.borrow_mut().graph.links.insert(obj.id, LinkEntry { output_node, input_node });
                        publish(&st, &tx);
                    }
                }
                ObjectType::Metadata => {
                    if props.get("metadata.name").map(String::as_str) != Some("default") {
                        return;
                    }
                    let metadata: Metadata = match registry.bind(obj) {
                        Ok(m) => m,
                        Err(e) => return warn!(id = obj.id, "bind metadata: {e}"),
                    };
                    let (st_md, tx_md) = (st.clone(), tx.clone());
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _type, value| {
                            if subject == 0 && key == Some("default.audio.sink") {
                                st_md.borrow_mut().graph.default_sink = value.and_then(parse_default_sink);
                                publish(&st_md, &tx_md);
                            } else if subject == 0 && key.is_none() {
                                // All properties cleared.
                                st_md.borrow_mut().graph.default_sink = None;
                                publish(&st_md, &tx_md);
                            }
                            0
                        })
                        .register();
                    st.borrow_mut().metadata = Some((obj.id, metadata, listener));
                }
                _ => {}
            }
        })
        .global_remove({
            let st = state.clone();
            let tx = graph_tx.clone();
            move |id| {
                let unused = {
                    let mut s = st.borrow_mut();
                    let s = &mut *s;
                    let unused = if s.nodes.contains_key(&id) { release_stream(s, id, None) } else { Vec::new() };
                    s.graph.nodes.remove(&id);
                    s.nodes.remove(&id);
                    s.graph.devices.remove(&id);
                    s.devices.remove(&id);
                    s.graph.links.remove(&id);
                    if s.metadata.as_ref().is_some_and(|(mid, _, _)| *mid == id) {
                        s.metadata = None;
                        s.graph.default_sink = None;
                    }
                    unused
                };
                drop(unused);
                publish(&st, &tx);
            }
        })
        .register();

    // ---- core: initial sync and fatal errors ----
    let pending = core.sync(0)?;
    let main_loop_weak = main_loop.downgrade();
    let st = state.clone();
    let tx = graph_tx.clone();
    let ready_done = ready.clone();
    let _core_listener = core
        .add_listener_local()
        .done(move |id, seq| {
            if id == pw::core::PW_ID_CORE && seq == pending {
                if !st.borrow().initialized {
                    st.borrow_mut().initialized = true;
                    publish(&st, &tx);
                    debug!(nodes = st.borrow().graph.nodes.len(), "initial PipeWire graph ready");
                    if let Some(r) = ready_done.borrow_mut().take() {
                        let _ = r.send(Ok(()));
                    }
                }
            }
        })
        .error(move |id, _seq, res, message| {
            warn!(id, res, "PipeWire error: {message}");
            if id == pw::core::PW_ID_CORE {
                // The connection itself failed (daemon gone): stop; the async
                // side notices the closed watch channel.
                if let Some(ml) = main_loop_weak.upgrade() {
                    ml.quit();
                }
            }
        })
        .register();

    // ---- commands from the async side ----
    let main_loop_weak = main_loop.downgrade();
    let st = state.clone();
    let tx = graph_tx.clone();
    let ctx = context.clone();
    let _cmd_receiver = cmd_rx.attach(main_loop.loop_(), move |cmd| {
        debug!(?cmd, "PipeWire command");
        match cmd {
            Cmd::SetTarget { stream_node, target } => {
                let group = match &target {
                    Target::Group { members } => {
                        let ids: Vec<DeviceId> = members.iter().map(|(n, _)| DeviceId::new(n.as_str())).collect();
                        Some(group_name(&ids))
                    }
                    _ => None,
                };
                // Load the group sink first so it exists before the stream is
                // pointed at it (both go to the server in order).
                if let (Some(name), Target::Group { members }) = (&group, &target) {
                    let loaded = st.borrow().groups.contains_key(name);
                    if !loaded {
                        let args = group_args(name, members);
                        match Module::load(&ctx, "libpipewire-module-combine-stream", &args) {
                            Some(module) => {
                                info!(group = %name, members = members.len(), "group sink created");
                                let mut s = st.borrow_mut();
                                s.graph.groups.insert(name.clone(), members.iter().map(|(n, _)| n.clone()).collect());
                                s.groups.insert(name.clone(), Group { _module: module, streams: HashSet::new() });
                            }
                            None => return warn!(group = %name, "could not load combine-stream; is PipeWire >= 0.3.60?"),
                        }
                    }
                    if let Some(g) = st.borrow_mut().groups.get_mut(name) {
                        g.streams.insert(stream_node);
                    }
                }
                {
                    let s = st.borrow();
                    let Some((_, md, _)) = &s.metadata else {
                        return warn!("no default metadata; is WirePlumber running?");
                    };
                    match (&target, &group) {
                        (Target::Sink { serial }, _) => {
                            let value = serial.to_string();
                            md.set_property(stream_node, "target.object", Some("Spa:Id"), Some(&value));
                        }
                        // Our group nodes are looked up by name.
                        (Target::Group { .. }, Some(name)) => {
                            md.set_property(stream_node, "target.object", None, Some(name));
                        }
                        _ => md.set_property(stream_node, "target.object", None, None),
                    }
                    // Legacy key some older session managers still read.
                    md.set_property(stream_node, "target.node", None, None);
                }
                let unused = release_stream(&mut st.borrow_mut(), stream_node, group.as_deref());
                let changed = !unused.is_empty() || group.is_some();
                drop(unused);
                if changed {
                    publish(&st, &tx);
                }
            }
            Cmd::SetVolume { node, channels, linear } => {
                let s = st.borrow();
                let Some((proxy, _)) = s.nodes.get(&node) else {
                    return warn!(node, "volume for unknown node");
                };
                match volume_pod(channels, linear) {
                    Some(bytes) => match Pod::from_bytes(&bytes) {
                        Some(pod) => proxy.set_param(ParamType::Props, 0, pod),
                        None => warn!("invalid volume pod"),
                    },
                    None => warn!("could not serialize volume pod"),
                }
            }
            Cmd::Quit => {
                if let Some(ml) = main_loop_weak.upgrade() {
                    ml.quit();
                }
            }
        }
    });

    main_loop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spa_strings_are_quoted_and_escaped() {
        assert_eq!(spa_str("bluez_output.8E_5A.1"), "\"bluez_output.8E_5A.1\"");
        assert_eq!(spa_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(spa_str("line\nbreak"), "\"linebreak\"", "control characters are dropped");
    }

    #[test]
    fn group_args_name_every_member() {
        let args = group_args(
            "boombox.group.abc",
            &[
                ("alsa_output.pci".into(), "Speakers".into()),
                ("bluez_output.X".into(), "JBL \"Flip\"".into()),
            ],
        );
        assert!(args.contains("node.name = \"boombox.group.abc\""), "{args}");
        assert!(args.contains("node.description = \"Boom Box: Speakers + JBL \\\"Flip\\\"\""), "{args}");
        assert!(args.contains("{ node.name = \"alsa_output.pci\" } { node.name = \"bluez_output.X\" }"), "{args}");
        assert!(args.contains("combine.latency-compensate = true"), "{args}");
        assert!(args.contains("boombox.internal = true"), "{args}");
        assert_eq!(args.matches('{').count(), args.matches('}').count(), "balanced: {args}");
    }
}
