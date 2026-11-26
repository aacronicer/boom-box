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
//!
//! Network speakers: after the initial sync the thread loads
//! module-raop-discover into this process (unless the daemon already runs it
//! or `BOOMBOX_NETWORK_SPEAKERS=0`), so AirPlay speakers on the LAN appear as
//! ordinary sinks that can be routed and grouped. They vanish with the process.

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
use pw::spa::utils::{Id, SpaTypes};
use pw::spa::utils::dict::DictRef;
use pw::types::ObjectType;
use tokio::sync::{oneshot, watch};
use tracing::{debug, info, warn};

use crate::graph::{
    Graph, INTERNAL_PROP, Latency, LinkEntry, MEDIA_CLASS_PLAYBACK, MEDIA_CLASS_SINK, NodeEntry,
    Props, RouteEntry, app_id, group_name,
};
use crate::meter::Meters;
use crate::pw_module::Module;
use boombox_core::backend::BirthRoutes;
use boombox_core::model::{DeviceId, Levels, title_key};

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
    /// Start or stop the level meters (see [`crate::meter`]).
    Metering(bool),
    /// Where new streams should start (applied as each one appears).
    BirthRoutes(BirthRoutes),
    /// Give WirePlumber its settings back, wait until PipeWire has them, then
    /// stop; the sender fires when done.
    Shutdown(oneshot::Sender<()>),
    /// The busy sinks changed: open/close meters to match. Sent by the thread
    /// to itself, so it runs outside any other callback.
    SyncMeters,
    Quit,
}

pub struct PwThread {
    pub cmd: pw::channel::Sender<Cmd>,
}

/// Starts the thread. `ready` fires once the initial graph is complete
/// (after the first core sync round trip), or with the connection error.
pub fn spawn(
    graph_tx: watch::Sender<Graph>,
    levels_tx: watch::Sender<Levels>,
    ready: oneshot::Sender<Result<(), String>>,
) -> std::io::Result<PwThread> {
    let (cmd, cmd_rx) = pw::channel::channel::<Cmd>();
    let self_cmd = cmd.clone();
    std::thread::Builder::new().name("boombox-pipewire".into()).spawn(move || {
        let ready = Rc::new(RefCell::new(Some(ready)));
        if let Err(e) = run(cmd_rx, self_cmd, graph_tx, levels_tx, ready.clone()) {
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
    /// The `settings` metadata, for the graph clock rate and quantum.
    settings: Option<(u32, Metadata, MetadataListener)>,
    groups: HashMap<String, Group>,
    /// `module.name` of every module loaded in the PipeWire daemon.
    daemon_modules: HashSet<String>,
    /// AirPlay discovery loaded into this process, kept for the thread's lifetime.
    raop_discover: Option<Module>,
    /// Set once the initial sync completed; before that we don't publish.
    initialized: bool,
    /// Level meters for the VU needles.
    meters: Option<Meters>,
    /// This thread's own command channel, for work deferred out of callbacks.
    self_cmd: Option<pw::channel::Sender<Cmd>>,
    /// Where new streams should start, from the engine.
    birth: BirthRoutes,
    /// Playback nodes already placed at birth (once each).
    born: HashSet<u32>,
    /// WirePlumber's live settings (`sm-settings`), while bound.
    sm_settings: Option<(u32, Metadata, MetadataListener)>,
    /// `node.stream.restore-target` as it was before Boom Box turned it off.
    restore_target_was: Option<Option<String>>,
    /// Shutting down: the sync that confirms PipeWire has our last changes.
    quitting: Option<(pw::spa::utils::result::AsyncSeq, oneshot::Sender<()>)>,
}

/// WirePlumber's per-app stream target memory. It keeps one target per app
/// and puts every new stream there, which fights per-tab routes and makes
/// each new stream (every song of a playlist) start on the wrong device.
/// Boom Box owns routing while it runs, so it turns this off, and puts it
/// back when it quits.
const WP_RESTORE_TARGET: &str = "node.stream.restore-target";

/// Places a new playback stream where Boom Box wants it before WirePlumber
/// links it anywhere: the Linux counterpart of Windows' per-app audio
/// policy. Returns the node and the `target.object` value to set.
fn birth_target(s: &mut State, id: u32) -> Option<(u32, String, Option<&'static str>)> {
    let n = s.graph.nodes.get(&id)?;
    if !n.is_playback() || n.serial().is_none() || !s.born.insert(id) {
        return None;
    }
    let app = app_id(&n.props);
    let title = n.prop("media.name").map(title_key);
    let devices = s.birth.lookup(&app, title.as_deref(), std::time::Instant::now())?.to_vec();
    match devices.as_slice() {
        [one] => {
            let serial = s.graph.sink(one)?.serial()?;
            Some((id, serial.to_string(), Some("Spa:Id")))
        }
        // A group only if its sink is already loaded; the engine sets up the rest.
        many => {
            let name = group_name(many);
            s.groups.contains_key(&name).then_some((id, name, None))
        }
    }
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
        // Apps moved between outputs: the meters follow (outside this callback).
        if let (Some(meters), Some(cmd)) = (&st.meters, &st.self_cmd) {
            if meters.needs_sync(&st.graph.busy_sinks()) {
                let _ = cmd.send(Cmd::SyncMeters);
            }
        }
    }
}

/// Gives WirePlumber its per-app stream targets back (see [`WP_RESTORE_TARGET`]).
fn restore_wireplumber(s: &State) {
    if let Some((_, md, _)) = &s.sm_settings {
        let was = s.restore_target_was.clone().flatten().unwrap_or_else(|| "true".to_owned());
        md.set_property(0, WP_RESTORE_TARGET, Some("Spa:String:JSON"), Some(&was));
        info!(value = %was, "WirePlumber's per-app stream targets restored");
    }
}

fn sync_meters(state: &Shared, core: &pw::core::CoreRc) {
    let mut st = state.borrow_mut();
    let busy = st.graph.busy_sinks();
    if let Some(meters) = st.meters.as_mut() {
        meters.sync(core, &busy);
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

/// Reads one `Route` param object; `None` unless it is an output route with props.
fn parse_route(pod: &Pod) -> Option<RouteEntry> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(obj) = value else { return None };
    let (mut index, mut device, mut output, mut volumes, mut mute) = (None, None, false, None, false);
    for p in obj.properties {
        match (p.key, p.value) {
            (pw::spa::sys::SPA_PARAM_ROUTE_index, Value::Int(i)) => index = Some(i),
            (pw::spa::sys::SPA_PARAM_ROUTE_device, Value::Int(d)) => device = Some(d),
            (pw::spa::sys::SPA_PARAM_ROUTE_direction, Value::Id(Id(d))) => {
                output = d == pw::spa::sys::SPA_DIRECTION_OUTPUT;
            }
            (pw::spa::sys::SPA_PARAM_ROUTE_props, Value::Object(props)) => {
                for q in props.properties {
                    match (q.key, q.value) {
                        (pw::spa::sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                            volumes = Some(v);
                        }
                        (pw::spa::sys::SPA_PROP_mute, Value::Bool(b)) => mute = b,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if !output {
        return None;
    }
    Some(RouteEntry { index: index?, device: device?, volumes: volumes?, mute })
}

/// Reads one `Latency` param object: its direction and minimum latency.
fn parse_latency(pod: &Pod) -> Option<(u32, Latency)> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(obj) = value else { return None };
    let mut direction = None;
    let mut latency = Latency::default();
    for p in obj.properties {
        match (p.key, p.value) {
            (pw::spa::sys::SPA_PARAM_LATENCY_direction, Value::Id(Id(d))) => direction = Some(d),
            (pw::spa::sys::SPA_PARAM_LATENCY_minQuantum, Value::Float(q)) => latency.min_quantum = q,
            (pw::spa::sys::SPA_PARAM_LATENCY_minRate, Value::Int(r)) => {
                latency.min_rate = u32::try_from(r).unwrap_or(0);
            }
            (pw::spa::sys::SPA_PARAM_LATENCY_minNs, Value::Long(ns)) => {
                latency.min_ns = u64::try_from(ns).unwrap_or(0);
            }
            _ => {}
        }
    }
    Some((direction?, latency))
}

/// `BOOMBOX_NETWORK_SPEAKERS=0` (or false/off/no) turns AirPlay discovery off.
fn network_speakers_enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no"))
}

const RAOP_DISCOVER: &str = "libpipewire-module-raop-discover";

/// Loads AirPlay discovery into this process unless it is turned off or the
/// daemon already runs it (which would list every speaker twice).
fn start_network_discovery(state: &Shared, context: &pw::context::Context) {
    let env = std::env::var("BOOMBOX_NETWORK_SPEAKERS").ok();
    if !network_speakers_enabled(env.as_deref()) {
        return info!("AirPlay discovery off (BOOMBOX_NETWORK_SPEAKERS={})", env.unwrap_or_default());
    }
    debug!(modules = ?state.borrow().daemon_modules, "modules in the PipeWire daemon");
    if state.borrow().daemon_modules.contains(RAOP_DISCOVER) {
        return info!("AirPlay discovery already runs in the PipeWire daemon; not loading it again");
    }
    match Module::load(context, RAOP_DISCOVER, "{ }") {
        Some(module) => {
            info!("AirPlay discovery started ({RAOP_DISCOVER}); speakers on the LAN appear as devices");
            state.borrow_mut().raop_discover = Some(module);
        }
        None => warn!(
            "could not load {RAOP_DISCOVER}: AirPlay speakers will not be listed \
             (module missing, or Avahi not running?)"
        ),
    }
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

/// A `Route` param that sets the volume of a card's route, the way the
/// desktop's volume control does (and `save` so the card remembers it).
fn route_volume_pod(index: i32, device: i32, channels: usize, linear: f32) -> Option<Vec<u8>> {
    let props = Object {
        type_: SpaTypes::ObjectParamProps.as_raw(),
        id: ParamType::Route.as_raw(),
        properties: vec![Property {
            key: pw::spa::sys::SPA_PROP_channelVolumes,
            flags: PropertyFlags::empty(),
            value: Value::ValueArray(ValueArray::Float(vec![linear; channels.max(1)])),
        }],
    };
    let prop = |key, value| Property { key, flags: PropertyFlags::empty(), value };
    let obj = Object {
        type_: SpaTypes::ObjectParamRoute.as_raw(),
        id: ParamType::Route.as_raw(),
        properties: vec![
            prop(pw::spa::sys::SPA_PARAM_ROUTE_index, Value::Int(index)),
            prop(pw::spa::sys::SPA_PARAM_ROUTE_device, Value::Int(device)),
            prop(pw::spa::sys::SPA_PARAM_ROUTE_props, Value::Object(props)),
            prop(pw::spa::sys::SPA_PARAM_ROUTE_save, Value::Bool(true)),
        ],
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

/// Forgets everything the `settings` metadata told us about the graph clock.
fn clear_clock(graph: &mut Graph) {
    graph.clock_rate = None;
    graph.clock_quantum = None;
    graph.clock_force_rate = None;
    graph.clock_force_quantum = None;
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
    self_cmd: pw::channel::Sender<Cmd>,
    graph_tx: watch::Sender<Graph>,
    levels_tx: watch::Sender<Levels>,
    ready: Rc<RefCell<Option<oneshot::Sender<Result<(), String>>>>>,
) -> Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;
    let state: Shared = Rc::new(RefCell::new(State {
        meters: Some(Meters::new(levels_tx)),
        self_cmd: Some(self_cmd),
        ..State::default()
    }));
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
                            let mask = info.change_mask();
                            let mut changed = false;
                            {
                                let mut s = st_info.borrow_mut();
                                let Some(n) = s.graph.nodes.get_mut(&id) else { return };
                                if mask.contains(NodeChangeMask::STATE) {
                                    let running = matches!(info.state(), pw::node::NodeState::Running);
                                    changed |= std::mem::replace(&mut n.running, running) != running;
                                }
                                // Info events carry props only when PROPS is in the
                                // change mask; otherwise the dict is empty, so never
                                // replace — merge, and only when props changed.
                                if mask.contains(NodeChangeMask::PROPS)
                                    && let Some(dict) = info.props()
                                {
                                    n.props.extend(dict_to_props(dict));
                                    changed = true;
                                }
                            }
                            // First props of a new stream: point it at its device now.
                            let placed = if changed { birth_target(&mut st_info.borrow_mut(), id) } else { None };
                            if let Some((node, target, kind)) = placed {
                                let s = st_info.borrow();
                                if let Some((_, md, _)) = &s.metadata {
                                    debug!(node, %target, "new stream placed at birth");
                                    md.set_property(node, "target.object", kind, Some(&target));
                                }
                            }
                            if changed {
                                publish(&st_info, &tx_info);
                            }
                        })
                        .param(move |_seq, kind, _index, _next, pod| {
                            let Some(pod) = pod else { return };
                            {
                                let mut s = st_param.borrow_mut();
                                let Some(n) = s.graph.nodes.get_mut(&id) else { return };
                                match kind {
                                    ParamType::Props => {
                                        // Nodes report several Props objects; only the one
                                        // carrying channelVolumes is the volume we want.
                                        let Some((Some(volumes), mute)) = parse_props(pod) else { return };
                                        n.volumes = volumes;
                                        if let Some(m) = mute {
                                            n.mute = m;
                                        }
                                    }
                                    ParamType::Latency => {
                                        // One object per direction; a sink's playback
                                        // latency is the Input one (see graph::Latency).
                                        let Some((direction, latency)) = parse_latency(pod) else { return };
                                        if direction != pw::spa::sys::SPA_DIRECTION_INPUT {
                                            return;
                                        }
                                        n.latency = Some(latency);
                                    }
                                    _ => return,
                                }
                            }
                            publish(&st_param, &tx_param);
                        })
                        .register();
                    if class == Some(MEDIA_CLASS_SINK) {
                        node.subscribe_params(&[ParamType::Props, ParamType::Latency]);
                    } else {
                        node.subscribe_params(&[ParamType::Props]);
                    }
                    let mut s = st.borrow_mut();
                    s.graph.nodes.insert(id, NodeEntry { id, props, ..Default::default() });
                    s.nodes.insert(id, (node, listener));
                }
                ObjectType::Device => {
                    let device: PwDevice = match registry.bind(obj) {
                        Ok(d) => d,
                        Err(e) => return warn!(id = obj.id, "bind device: {e}"),
                    };
                    let id = obj.id;
                    let (st_info, tx_info) = (st.clone(), tx.clone());
                    let (st_param, tx_param) = (st.clone(), tx.clone());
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
                        // Active routes carry a card's real volume (see graph::RouteEntry).
                        .param(move |_seq, kind, _index, _next, pod| {
                            if kind != ParamType::Route {
                                return;
                            }
                            let Some(route) = pod.and_then(parse_route) else { return };
                            {
                                let mut s = st_param.borrow_mut();
                                let routes = s.graph.routes.entry(id).or_default();
                                // One active route per card profile device.
                                routes.retain(|r| r.device != route.device);
                                routes.push(route);
                            }
                            publish(&st_param, &tx_param);
                        })
                        .register();
                    device.subscribe_params(&[ParamType::Route]);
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
                ObjectType::Module => {
                    if let Some(name) = props.get("module.name") {
                        st.borrow_mut().daemon_modules.insert(name.clone());
                    }
                }
                ObjectType::Metadata if props.get("metadata.name").map(String::as_str) == Some("sm-settings") => {
                    let metadata: Metadata = match registry.bind(obj) {
                        Ok(m) => m,
                        Err(e) => return warn!(id = obj.id, "bind WirePlumber settings: {e}"),
                    };
                    let st_md = st.clone();
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _type, value| {
                            // The first value we hear is WirePlumber's own (sent on
                            // bind, before our change arrives): remember it.
                            if subject == 0 && key == Some(WP_RESTORE_TARGET) {
                                let mut s = st_md.borrow_mut();
                                if s.restore_target_was.is_none() {
                                    s.restore_target_was = Some(value.map(str::to_owned));
                                }
                            }
                            0
                        })
                        .register();
                    metadata.set_property(0, WP_RESTORE_TARGET, Some("Spa:String:JSON"), Some("false"));
                    info!("WirePlumber's per-app stream targets are off while Boom Box runs");
                    st.borrow_mut().sm_settings = Some((obj.id, metadata, listener));
                }
                ObjectType::Metadata if props.get("metadata.name").map(String::as_str) == Some("settings") => {
                    let metadata: Metadata = match registry.bind(obj) {
                        Ok(m) => m,
                        Err(e) => return warn!(id = obj.id, "bind settings metadata: {e}"),
                    };
                    let (st_md, tx_md) = (st.clone(), tx.clone());
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _type, value| {
                            if subject != 0 {
                                return 0;
                            }
                            let parse = || value.and_then(|v| v.trim().parse::<u32>().ok()).filter(|v| *v > 0);
                            {
                                let mut s = st_md.borrow_mut();
                                match key {
                                    Some("clock.rate") => s.graph.clock_rate = parse(),
                                    Some("clock.quantum") => s.graph.clock_quantum = parse(),
                                    // 0 (the default) means "not forced": parse() drops it.
                                    Some("clock.force-rate") => s.graph.clock_force_rate = parse(),
                                    Some("clock.force-quantum") => s.graph.clock_force_quantum = parse(),
                                    None => clear_clock(&mut s.graph),
                                    _ => return 0,
                                }
                            }
                            publish(&st_md, &tx_md);
                            0
                        })
                        .register();
                    st.borrow_mut().settings = Some((obj.id, metadata, listener));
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
                    s.born.remove(&id);
                    s.nodes.remove(&id);
                    s.graph.devices.remove(&id);
                    s.graph.routes.remove(&id);
                    s.devices.remove(&id);
                    s.graph.links.remove(&id);
                    if s.metadata.as_ref().is_some_and(|(mid, _, _)| *mid == id) {
                        s.metadata = None;
                        s.graph.default_sink = None;
                    }
                    if s.settings.as_ref().is_some_and(|(mid, _, _)| *mid == id) {
                        s.settings = None;
                        clear_clock(&mut s.graph);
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
    let done_loop = main_loop.downgrade();
    let st = state.clone();
    let tx = graph_tx.clone();
    let ready_done = ready.clone();
    let ctx = context.clone();
    let _core_listener = core
        .add_listener_local()
        .done(move |id, seq| {
            // Shutting down and PipeWire has everything we sent: stop now.
            let finished = {
                let mut s = st.borrow_mut();
                match s.quitting.take() {
                    Some((q, done)) if id == pw::core::PW_ID_CORE && seq == q => Some(done),
                    other => {
                        s.quitting = other;
                        None
                    }
                }
            };
            if let Some(done) = finished {
                let _ = done.send(());
                if let Some(ml) = done_loop.upgrade() {
                    ml.quit();
                }
                return;
            }
            if id == pw::core::PW_ID_CORE && seq == pending {
                if !st.borrow().initialized {
                    st.borrow_mut().initialized = true;
                    publish(&st, &tx);
                    debug!(nodes = st.borrow().graph.nodes.len(), "initial PipeWire graph ready");
                    if let Some(r) = ready_done.borrow_mut().take() {
                        let _ = r.send(Ok(()));
                    }
                    // The registry is complete now, so we know whether the
                    // daemon already runs AirPlay discovery.
                    start_network_discovery(&st, &ctx);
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
    let meter_core = core.clone();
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
                // A card's speakers: change the route's volume, like the desktop does.
                // Setting the node there only adds a hidden software volume.
                if let Some((device, route)) = s.graph.nodes.get(&node).and_then(|n| s.graph.sink_route(n)) {
                    let Some((proxy, _)) = s.devices.get(&device) else {
                        return warn!(device, "volume for unknown card");
                    };
                    match route_volume_pod(route.index, route.device, route.volumes.len(), linear) {
                        Some(bytes) => match Pod::from_bytes(&bytes) {
                            Some(pod) => proxy.set_param(ParamType::Route, 0, pod),
                            None => warn!("invalid route volume pod"),
                        },
                        None => warn!("could not serialize route volume pod"),
                    }
                    return;
                }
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
            Cmd::Metering(on) => {
                if let Some(meters) = st.borrow_mut().meters.as_mut() {
                    meters.set_on(on);
                }
                sync_meters(&st, &meter_core);
            }
            Cmd::SyncMeters => sync_meters(&st, &meter_core),
            Cmd::BirthRoutes(routes) => st.borrow_mut().birth = routes,
            Cmd::Shutdown(done) => {
                restore_wireplumber(&st.borrow());
                match meter_core.sync(0) {
                    Ok(seq) => st.borrow_mut().quitting = Some((seq, done)),
                    Err(e) => {
                        warn!("PipeWire sync on shutdown: {e}");
                        let _ = done.send(());
                        if let Some(ml) = main_loop_weak.upgrade() {
                            ml.quit();
                        }
                    }
                }
            }
            Cmd::Quit => {
                restore_wireplumber(&st.borrow());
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
    fn route_volume_pod_is_what_the_desktop_sends() {
        let bytes = route_volume_pod(3, 7, 2, 0.5).unwrap();
        let (_, Value::Object(obj)) = PodDeserializer::deserialize_any_from(&bytes).unwrap() else { panic!() };
        assert_eq!(obj.type_, SpaTypes::ObjectParamRoute.as_raw());
        let get = |k| obj.properties.iter().find(|p| p.key == k).map(|p| p.value.clone());
        assert_eq!(get(pw::spa::sys::SPA_PARAM_ROUTE_index), Some(Value::Int(3)));
        assert_eq!(get(pw::spa::sys::SPA_PARAM_ROUTE_device), Some(Value::Int(7)));
        assert_eq!(get(pw::spa::sys::SPA_PARAM_ROUTE_save), Some(Value::Bool(true)));
        let Some(Value::Object(props)) = get(pw::spa::sys::SPA_PARAM_ROUTE_props) else { panic!() };
        assert_eq!(props.properties[0].value, Value::ValueArray(ValueArray::Float(vec![0.5, 0.5])));
    }

    #[test]
    fn output_routes_are_parsed_and_input_routes_skipped() {
        let route = |direction: u32| {
            let props = Object {
                type_: SpaTypes::ObjectParamProps.as_raw(),
                id: ParamType::Route.as_raw(),
                properties: vec![
                    Property { key: pw::spa::sys::SPA_PROP_mute, flags: PropertyFlags::empty(), value: Value::Bool(false) },
                    Property {
                        key: pw::spa::sys::SPA_PROP_channelVolumes,
                        flags: PropertyFlags::empty(),
                        value: Value::ValueArray(ValueArray::Float(vec![0.857_367, 0.857_367])),
                    },
                ],
            };
            let prop = |key, value| Property { key, flags: PropertyFlags::empty(), value };
            let obj = Object {
                type_: SpaTypes::ObjectParamRoute.as_raw(),
                id: ParamType::Route.as_raw(),
                properties: vec![
                    prop(pw::spa::sys::SPA_PARAM_ROUTE_index, Value::Int(3)),
                    prop(pw::spa::sys::SPA_PARAM_ROUTE_direction, Value::Id(Id(direction))),
                    prop(pw::spa::sys::SPA_PARAM_ROUTE_device, Value::Int(7)),
                    prop(pw::spa::sys::SPA_PARAM_ROUTE_props, Value::Object(props)),
                ],
            };
            PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj)).unwrap().0.into_inner()
        };
        let out = route(pw::spa::sys::SPA_DIRECTION_OUTPUT);
        assert_eq!(
            parse_route(Pod::from_bytes(&out).unwrap()),
            Some(RouteEntry { index: 3, device: 7, volumes: vec![0.857_367, 0.857_367], mute: false })
        );
        let input = route(pw::spa::sys::SPA_DIRECTION_INPUT);
        assert_eq!(parse_route(Pod::from_bytes(&input).unwrap()), None);
    }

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
    fn latency_pod(direction: u32, min_quantum: f32, min_rate: i32, min_ns: i64) -> Vec<u8> {
        let prop = |key, value| Property { key, flags: PropertyFlags::empty(), value };
        let obj = Object {
            type_: SpaTypes::ObjectParamLatency.as_raw(),
            id: ParamType::Latency.as_raw(),
            properties: vec![
                prop(pw::spa::sys::SPA_PARAM_LATENCY_direction, Value::Id(Id(direction))),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_minQuantum, Value::Float(min_quantum)),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_maxQuantum, Value::Float(min_quantum)),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_minRate, Value::Int(min_rate)),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_maxRate, Value::Int(min_rate)),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_minNs, Value::Long(min_ns)),
                prop(pw::spa::sys::SPA_PARAM_LATENCY_maxNs, Value::Long(min_ns)),
            ],
        };
        PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj)).unwrap().0.into_inner()
    }

    #[test]
    fn latency_pods_are_parsed() {
        let bytes = latency_pod(pw::spa::sys::SPA_DIRECTION_INPUT, 0.0, 0, 145_187_499);
        let (dir, l) = parse_latency(Pod::from_bytes(&bytes).unwrap()).unwrap();
        assert_eq!(dir, pw::spa::sys::SPA_DIRECTION_INPUT);
        assert_eq!(l, Latency { min_quantum: 0.0, min_rate: 0, min_ns: 145_187_499 });

        let bytes = latency_pod(pw::spa::sys::SPA_DIRECTION_OUTPUT, 0.0, 5496, 0);
        let (dir, l) = parse_latency(Pod::from_bytes(&bytes).unwrap()).unwrap();
        assert_eq!(dir, pw::spa::sys::SPA_DIRECTION_OUTPUT);
        assert_eq!(l.min_rate, 5496);

        // Negative values are clamped instead of wrapping.
        let bytes = latency_pod(pw::spa::sys::SPA_DIRECTION_INPUT, 1.0, -5, -1);
        let (_, l) = parse_latency(Pod::from_bytes(&bytes).unwrap()).unwrap();
        assert_eq!(l, Latency { min_quantum: 1.0, min_rate: 0, min_ns: 0 });
    }

    #[test]
    fn props_pods_are_not_latency() {
        let bytes = volume_pod(2, 0.5).unwrap();
        let pod = Pod::from_bytes(&bytes).unwrap();
        assert!(parse_latency(pod).is_none(), "no direction: not a Latency object");
        let (volumes, _) = parse_props(pod).unwrap();
        assert_eq!(volumes, Some(vec![0.5, 0.5]));
    }

    #[test]
    fn network_speakers_switch() {
        assert!(network_speakers_enabled(None));
        assert!(network_speakers_enabled(Some("1")));
        assert!(network_speakers_enabled(Some("")));
        for off in ["0", "false", "OFF", " no "] {
            assert!(!network_speakers_enabled(Some(off)), "{off}");
        }
    }
}
