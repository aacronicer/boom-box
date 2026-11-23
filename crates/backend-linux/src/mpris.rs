// SPDX-License-Identifier: Apache-2.0
//! MPRIS media sessions over the D-Bus session bus.
//!
//! [`MediaSessions`] tracks every `org.mpris.MediaPlayer2.*` player on the session bus:
//! it reads each player when it appears, follows `PropertiesChanged` for the
//! `org.mpris.MediaPlayer2.Player` interface, drops players whose bus name vanishes, and
//! broadcasts every change as a [`MediaEvent`]. The PipeWire backend matches players to
//! audio streams with [`MediaSessions::find`] and forwards media keys with
//! [`MediaSessions::control`].
//!
//! Notes from real players:
//! - Firefox and Chromium sometimes send partial `Metadata` or invalidate properties instead
//!   of sending values, so every relevant change triggers a fresh `GetAll`.
//! - Browsers often play audio from a child process, so [`MediaSessions::find`] also
//!   accepts a player whose pid is a near ancestor of the stream's pid.
//! - `file://` artwork is unreachable from a phone, so it is inlined as a `data:` URL.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use boombox_core::model::{MediaAction, MediaInfo, PlaybackState};
use futures::StreamExt;
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast;
use tokio::task::AbortHandle;
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant};

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_NAMESPACE: &str = "org.mpris.MediaPlayer2";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
const DBUS_NAME: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const DBUS_IFACE: &str = "org.freedesktop.DBus";

/// `file://` artwork larger than this is dropped instead of inlined.
const MAX_ARTWORK_BYTES: u64 = 256 * 1024;
/// Reading one artwork file gives up after this long.
const ARTWORK_READ_TIMEOUT: Duration = Duration::from_secs(2);
/// A player whose first read fails is read once more after this long: some players
/// claim their bus name before exporting `/org/mpris/MediaPlayer2`.
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// D-Bus calls to a player that hangs give up after this long.
const METHOD_TIMEOUT: Duration = Duration::from_secs(5);
const EVENT_CAPACITY: usize = 64;
/// How many parent processes [`MediaSessions::find`] walks up from a stream's pid.
const MAX_ANCESTOR_DEPTH: usize = 4;
/// Players that only mirror other players (playerctld proxies the "active" one).
const IGNORED_PLAYERS: &[&str] = &["playerctld"];
/// Player properties that feed [`MediaInfo`].
const RELEVANT_PROPERTIES: &[&str] = &[
    "Metadata",
    "PlaybackStatus",
    "CanPlay",
    "CanPause",
    "CanGoNext",
    "CanGoPrevious",
    "CanControl",
];

type Properties = HashMap<String, OwnedVariant>;

/// One MPRIS player on the session bus.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Well-known bus name, e.g. `org.mpris.MediaPlayer2.firefox.instance_1_227`.
    pub bus_name: String,
    /// Process id of the bus name's owner.
    pub pid: Option<u32>,
    /// `Identity` from the root interface, e.g. "Mozilla Firefox".
    pub identity: Option<String>,
    /// `DesktopEntry` from the root interface, e.g. "firefox".
    pub desktop_entry: Option<String>,
    pub media: MediaInfo,
}

#[derive(Debug, Clone)]
pub enum MediaEvent {
    /// A player appeared or its media info changed.
    Changed(Player),
    /// A player left the bus.
    Removed { bus_name: String },
}

/// Live view of the MPRIS players on the session bus. Cheap to clone; background tasks
/// stop when the last clone is dropped.
#[derive(Clone)]
pub struct MediaSessions {
    inner: Arc<Inner>,
}

struct Inner {
    conn: Connection,
    state: Mutex<State>,
    events: broadcast::Sender<MediaEvent>,
    tasks: Mutex<Vec<AbortHandle>>,
}

#[derive(Default)]
struct State {
    players: HashMap<String, Player>,
    /// Bus name -> unique name of its current owner.
    owners: HashMap<String, String>,
    /// Bus name -> `mpris:artUrl` as the player sent it, to reuse the resolved artwork.
    raw_artwork: HashMap<String, String>,
    /// Bus name -> generation of the newest committed read. A read that started earlier
    /// than the committed one is stale and dropped; a newer read that fails does not
    /// discard an older one that succeeded.
    generations: HashMap<String, u64>,
    next_generation: u64,
}

impl State {
    /// Forgets everything about `name` and records its new owner (if any). Returns
    /// whether a player was known under that name.
    fn set_owner(&mut self, name: &str, new_owner: &str) -> bool {
        self.owners.remove(name);
        self.raw_artwork.remove(name);
        self.generations.remove(name);
        let removed = self.players.remove(name).is_some();
        if !new_owner.is_empty() {
            self.owners.insert(name.to_owned(), new_owner.to_owned());
        }
        removed
    }

    /// Starts a read of `bus_name`; returns its generation and what is already known
    /// about the player (reused instead of re-reading pid and identity).
    fn begin_read(&mut self, bus_name: &str) -> (u64, Option<Player>, Option<String>) {
        self.next_generation += 1;
        let known = self.players.get(bus_name).cloned();
        let raw_artwork = self.raw_artwork.get(bus_name).cloned();
        (self.next_generation, known, raw_artwork)
    }

    /// Stores a finished read unless the player vanished, changed owner or a read that
    /// started later was stored meanwhile. Returns whether the stored player changed.
    fn commit(
        &mut self,
        owner: &str,
        generation: u64,
        player: &Player,
        raw_artwork: Option<String>,
    ) -> bool {
        let name = player.bus_name.as_str();
        if self.owners.get(name).is_none_or(|o| o != owner)
            || self.generations.get(name).is_some_and(|&g| g > generation)
        {
            return false;
        }
        self.generations.insert(name.to_owned(), generation);
        match raw_artwork {
            Some(raw) => self.raw_artwork.insert(name.to_owned(), raw),
            None => self.raw_artwork.remove(name),
        };
        if self.players.get(name) == Some(player) {
            return false;
        }
        self.players.insert(name.to_owned(), player.clone());
        true
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let tasks = self.tasks.get_mut().unwrap_or_else(|e| e.into_inner());
        for task in tasks.drain(..) {
            task.abort();
        }
    }
}

impl MediaSessions {
    /// Connects to the session bus, reads every existing player and starts watching for
    /// players appearing, changing and vanishing.
    pub async fn connect() -> zbus::Result<Self> {
        let conn = zbus::connection::Builder::session()
            .method_timeout(METHOD_TIMEOUT)
            .build()
            .await?;

        // Subscribe before listing names so nothing slips between the two.
        let owner_rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(DBUS_NAME)
            .interface(DBUS_IFACE)
            .member("NameOwnerChanged")
            .arg0ns(MPRIS_NAMESPACE)
            .build()?;
        let properties_rule = MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(PROPERTIES_IFACE)
            .member("PropertiesChanged")
            .path(MPRIS_PATH)
            .arg(0, PLAYER_IFACE)
            .build()?;
        let owner_stream = MessageStream::for_match_rule(owner_rule, &conn, None).await?;
        let properties_stream =
            MessageStream::for_match_rule(properties_rule, &conn, None).await?;

        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let inner = Arc::new(Inner {
            conn,
            state: Mutex::new(State::default()),
            events,
            tasks: Mutex::new(Vec::new()),
        });
        let weak = Arc::downgrade(&inner);
        let owner_task = tokio::spawn(watch_owners(weak.clone(), owner_stream));
        let properties_task = tokio::spawn(watch_properties(weak, properties_stream));
        inner
            .lock_tasks()
            .extend([owner_task.abort_handle(), properties_task.abort_handle()]);

        let names: Vec<String> = inner
            .conn
            .call_method(Some(DBUS_NAME), DBUS_PATH, Some(DBUS_IFACE), "ListNames", &())
            .await?
            .body()
            .deserialize()?;
        let mut loads = Vec::new();
        for name in names.into_iter().filter(|n| is_player_name(n)) {
            match name_owner(&inner.conn, &name).await {
                Ok(owner) => {
                    // If NameOwnerChanged for this name was handled meanwhile, it is newer
                    // than our GetNameOwner reply and its handler already loads the player.
                    let mut state = inner.lock_state();
                    if state.owners.contains_key(&name) {
                        continue;
                    }
                    state.owners.insert(name.clone(), owner.clone());
                    drop(state);
                    let inner = inner.clone();
                    loads.push(async move {
                        if !load_player(inner.clone(), name.clone(), owner.clone()).await {
                            // Retry in the background so a broken player does not slow
                            // down connecting.
                            tokio::spawn(retry_load(Arc::downgrade(&inner), name, owner));
                        }
                    });
                }
                Err(e) => tracing::debug!(%name, error = %e, "mpris: no owner"),
            }
        }
        futures::future::join_all(loads).await;

        Ok(Self { inner })
    }

    /// Receives every [`MediaEvent`] from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<MediaEvent> {
        self.inner.events.subscribe()
    }

    /// Every known player, sorted by bus name.
    pub fn players(&self) -> Vec<Player> {
        let mut players: Vec<Player> = self.inner.lock_state().players.values().cloned().collect();
        players.sort_by(|a, b| a.bus_name.cmp(&b.bus_name));
        players
    }

    /// Finds the player behind an audio stream, from the stream's process id and the
    /// names the stream's app goes by (PipeWire `application.name`,
    /// `application.process.binary`, ...). See [`match_player`] for the rules.
    pub fn find(&self, pid: Option<u32>, app_names: &[&str]) -> Option<Player> {
        let players = self.players();
        let ancestors = pid.map(process_ancestors).unwrap_or_default();
        match_player(&players, pid, &ancestors, app_names).cloned()
    }

    /// Sends a transport command to a player.
    pub async fn control(&self, bus_name: &str, action: MediaAction) -> zbus::Result<()> {
        // Only ever call MPRIS players, whatever name a caller passes in.
        if !is_player_name(bus_name) {
            return Err(zbus::Error::Failure(format!("not an MPRIS player: {bus_name}")));
        }
        let method = match action {
            MediaAction::Play => "Play",
            MediaAction::Pause => "Pause",
            MediaAction::PlayPause => "PlayPause",
            MediaAction::Next => "Next",
            MediaAction::Previous => "Previous",
        };
        self.inner
            .conn
            .call_method(Some(bus_name), MPRIS_PATH, Some(PLAYER_IFACE), method, &())
            .await?;
        Ok(())
    }
}

impl Inner {
    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_tasks(&self) -> MutexGuard<'_, Vec<AbortHandle>> {
        self.tasks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, event: MediaEvent) {
        // No receivers is fine.
        let _ = self.events.send(event);
    }

    fn handle_owner_change(self: &Arc<Self>, name: String, new_owner: String) {
        if !is_player_name(&name) {
            return;
        }
        let removed = self.lock_state().set_owner(&name, &new_owner);
        if removed {
            self.send(MediaEvent::Removed {
                bus_name: name.clone(),
            });
        }
        if !new_owner.is_empty() {
            let inner = self.clone();
            tokio::spawn(async move {
                if !load_player(inner.clone(), name.clone(), new_owner.clone()).await {
                    retry_load(Arc::downgrade(&inner), name, new_owner).await;
                }
            });
        }
    }

    fn handle_properties_changed(self: &Arc<Self>, sender: &str) {
        let targets: Vec<(String, String)> = self
            .lock_state()
            .owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == sender)
            .map(|(name, owner)| (name.clone(), owner.clone()))
            .collect();
        for (name, owner) in targets {
            tokio::spawn(load_player(self.clone(), name, owner));
        }
    }

    fn commit(&self, owner: &str, generation: u64, player: Player, raw_artwork: Option<String>) {
        let changed = self.lock_state().commit(owner, generation, &player, raw_artwork);
        if changed {
            self.send(MediaEvent::Changed(player));
        }
    }
}

async fn watch_owners(inner: Weak<Inner>, mut stream: MessageStream) {
    while let Some(msg) = stream.next().await {
        let msg = match msg {
            Ok(msg) => msg,
            Err(e) => {
                tracing::debug!(error = %e, "mpris: bad NameOwnerChanged message");
                continue;
            }
        };
        let Ok((name, _old, new)) = msg.body().deserialize::<(String, String, String)>() else {
            continue;
        };
        let Some(inner) = inner.upgrade() else { return };
        inner.handle_owner_change(name, new);
    }
    tracing::warn!("mpris: session bus connection closed; players are no longer tracked");
}

async fn watch_properties(inner: Weak<Inner>, mut stream: MessageStream) {
    while let Some(msg) = stream.next().await {
        let msg = match msg {
            Ok(msg) => msg,
            Err(e) => {
                tracing::debug!(error = %e, "mpris: bad PropertiesChanged message");
                continue;
            }
        };
        let Some(sender) = msg.header().sender().map(|s| s.to_string()) else {
            continue;
        };
        let Ok((interface, changed, invalidated)) = msg
            .body()
            .deserialize::<(String, Properties, Vec<String>)>()
        else {
            continue;
        };
        if interface != PLAYER_IFACE || !is_relevant_change(&changed, &invalidated) {
            continue;
        }
        let Some(inner) = inner.upgrade() else { break };
        inner.handle_properties_changed(&sender);
    }
}

/// Reads a player (in full the first time, only the Player interface afterwards) and
/// stores the result. Returns false if the player could not be read.
async fn load_player(inner: Arc<Inner>, bus_name: String, owner: String) -> bool {
    let (generation, known, previous_raw_artwork) = inner.lock_state().begin_read(&bus_name);
    let previous_artwork = known.as_ref().and_then(|p| p.media.artwork_url.clone());
    let read = read_player(&inner.conn, &bus_name, &owner, known);
    let (mut player, raw_artwork) = match read.await {
        Ok(read) => read,
        Err(e) => {
            tracing::debug!(%bus_name, error = %e, "mpris: cannot read player");
            return false;
        }
    };
    // Reuse the resolved artwork while `mpris:artUrl` is unchanged, but only if it
    // resolved: a file that was missing or half-written last time may be complete now.
    player.media.artwork_url = match previous_artwork {
        Some(url) if raw_artwork.is_some() && raw_artwork == previous_raw_artwork => Some(url),
        _ => resolve_artwork(raw_artwork.as_deref()).await,
    };
    inner.commit(&owner, generation, player, raw_artwork);
    true
}

/// Reads a player once more if its first read failed and it is still unknown.
async fn retry_load(inner: Weak<Inner>, bus_name: String, owner: String) {
    tokio::time::sleep(RETRY_DELAY).await;
    let Some(inner) = inner.upgrade() else { return };
    let unread = {
        let state = inner.lock_state();
        state.owners.get(&bus_name) == Some(&owner) && !state.players.contains_key(&bus_name)
    };
    if unread {
        load_player(inner, bus_name, owner).await;
    }
}

/// Returns the player (with `artwork_url` unset) and its raw `mpris:artUrl`.
async fn read_player(
    conn: &Connection,
    bus_name: &str,
    owner: &str,
    known: Option<Player>,
) -> zbus::Result<(Player, Option<String>)> {
    let (pid, identity, desktop_entry) = match known {
        Some(p) => (p.pid, p.identity, p.desktop_entry),
        None => {
            let pid = match connection_pid(conn, owner).await {
                Ok(pid) => Some(pid),
                Err(e) => {
                    tracing::debug!(%bus_name, error = %e, "mpris: no pid");
                    None
                }
            };
            let root = get_all(conn, owner, ROOT_IFACE).await.unwrap_or_default();
            (
                pid,
                property_string(&root, "Identity"),
                property_string(&root, "DesktopEntry"),
            )
        }
    };
    let properties = get_all(conn, owner, PLAYER_IFACE).await?;
    let (media, raw_artwork) = media_from_properties(&properties);
    let player = Player {
        bus_name: bus_name.to_owned(),
        pid,
        identity,
        desktop_entry,
        media,
    };
    Ok((player, raw_artwork))
}

async fn get_all(conn: &Connection, destination: &str, interface: &str) -> zbus::Result<Properties> {
    conn.call_method(
        Some(destination),
        MPRIS_PATH,
        Some(PROPERTIES_IFACE),
        "GetAll",
        &interface,
    )
    .await?
    .body()
    .deserialize()
}

async fn name_owner(conn: &Connection, name: &str) -> zbus::Result<String> {
    conn.call_method(Some(DBUS_NAME), DBUS_PATH, Some(DBUS_IFACE), "GetNameOwner", &name)
        .await?
        .body()
        .deserialize()
}

async fn connection_pid(conn: &Connection, unique_name: &str) -> zbus::Result<u32> {
    conn.call_method(
        Some(DBUS_NAME),
        DBUS_PATH,
        Some(DBUS_IFACE),
        "GetConnectionUnixProcessID",
        &unique_name,
    )
    .await?
    .body()
    .deserialize()
}

fn is_player_name(name: &str) -> bool {
    name.strip_prefix(MPRIS_PREFIX)
        .is_some_and(|suffix| !suffix.is_empty() && !IGNORED_PLAYERS.contains(&player_suffix(suffix)))
}

/// Whether a `PropertiesChanged` payload touches anything that feeds [`MediaInfo`].
fn is_relevant_change(changed: &Properties, invalidated: &[String]) -> bool {
    changed.keys().chain(invalidated).any(|k| RELEVANT_PROPERTIES.contains(&k.as_str()))
}

// ---------------------------------------------------------------------------------------
// Property mapping

fn unwrap_variant<'v, 'a>(mut value: &'v Variant<'a>) -> &'v Variant<'a> {
    while let Variant::Variant(inner) = value {
        value = inner;
    }
    value
}

fn variant_str<'v>(value: &'v Variant<'_>) -> Option<&'v str> {
    match unwrap_variant(value) {
        Variant::Str(s) => Some(s),
        Variant::ObjectPath(p) => Some(p.as_str()),
        _ => None,
    }
}

fn variant_bool(value: &Variant<'_>) -> Option<bool> {
    match unwrap_variant(value) {
        Variant::Bool(b) => Some(*b),
        _ => None,
    }
}

/// A string, or an array of strings (some players send `xesam:artist` as a plain string).
fn variant_strings<'v>(value: &'v Variant<'_>) -> Vec<&'v str> {
    match unwrap_variant(value) {
        Variant::Array(array) => array.inner().iter().filter_map(variant_str).collect(),
        other => variant_str(other).into_iter().collect(),
    }
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn property_string(properties: &Properties, key: &str) -> Option<String> {
    properties.get(key).and_then(|v| variant_str(v)).and_then(non_empty)
}

fn property_bool(properties: &Properties, key: &str) -> Option<bool> {
    properties.get(key).and_then(|v| variant_bool(v))
}

#[derive(Debug, Default, PartialEq)]
struct Metadata {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    art_url: Option<String>,
}

fn parse_metadata(value: &Variant<'_>) -> Metadata {
    let mut metadata = Metadata::default();
    let Variant::Dict(dict) = unwrap_variant(value) else {
        return metadata;
    };
    for (key, value) in dict.iter() {
        let Some(key) = variant_str(key) else { continue };
        match key {
            "xesam:title" => metadata.title = variant_str(value).and_then(non_empty),
            "xesam:album" => metadata.album = variant_str(value).and_then(non_empty),
            "mpris:artUrl" => metadata.art_url = variant_str(value).and_then(non_empty),
            "xesam:artist" => {
                let artists: Vec<&str> = variant_strings(value)
                    .into_iter()
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .collect();
                metadata.artist = (!artists.is_empty()).then(|| artists.join(", "));
            }
            _ => {}
        }
    }
    metadata
}

fn parse_playback_status(status: Option<&str>) -> PlaybackState {
    match status {
        Some("Playing") => PlaybackState::Playing,
        Some("Paused") => PlaybackState::Paused,
        _ => PlaybackState::Stopped,
    }
}

/// Maps the `org.mpris.MediaPlayer2.Player` properties to [`MediaInfo`]. `artwork_url`
/// is left unset; the raw `mpris:artUrl` is returned for [`resolve_artwork`].
fn media_from_properties(properties: &Properties) -> (MediaInfo, Option<String>) {
    let metadata = properties.get("Metadata").map(|v| parse_metadata(v)).unwrap_or_default();
    let status = properties.get("PlaybackStatus").and_then(|v| variant_str(v));
    // CanControl = false means the player ignores every command.
    let controllable = property_bool(properties, "CanControl").unwrap_or(true);
    let can = |key: &str| controllable && property_bool(properties, key).unwrap_or(false);
    let media = MediaInfo {
        title: metadata.title,
        artist: metadata.artist,
        album: metadata.album,
        artwork_url: None,
        state: parse_playback_status(status),
        can_play: can("CanPlay"),
        can_pause: can("CanPause"),
        can_next: can("CanGoNext"),
        can_previous: can("CanGoPrevious"),
    };
    (media, metadata.art_url)
}

// ---------------------------------------------------------------------------------------
// Artwork

#[derive(Debug, PartialEq)]
enum ArtworkSource {
    /// Reachable as is (`http(s)://`, `data:`).
    Url(String),
    /// A local file to inline.
    File(PathBuf),
    Unsupported,
}

fn artwork_source(raw: &str) -> ArtworkSource {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    if ["http://", "https://", "data:"].iter().any(|p| lower.starts_with(p)) {
        return ArtworkSource::Url(raw.to_owned());
    }
    if lower.starts_with("file://") {
        let rest = &raw["file://".len()..];
        // `get` rather than slicing: byte 9 may fall inside a multibyte character.
        let rest = match rest.get(..9) {
            Some(host) if host.eq_ignore_ascii_case("localhost") => &rest[9..],
            _ => rest,
        };
        // Any other host is not a local file.
        if !rest.starts_with('/') {
            return ArtworkSource::Unsupported;
        }
        let bytes = percent_decode(rest);
        return ArtworkSource::File(PathBuf::from(OsStr::from_bytes(&bytes)));
    }
    // Some players send a bare absolute path.
    if raw.starts_with('/') {
        return ArtworkSource::File(PathBuf::from(raw));
    }
    ArtworkSource::Unsupported
}

fn percent_decode(s: &str) -> Vec<u8> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

async fn file_to_data_url(path: &Path) -> Option<String> {
    // A stuck filesystem (or a path swapped for a FIFO) must not stall the player read.
    let bytes = tokio::time::timeout(ARTWORK_READ_TIMEOUT, read_small_image(path))
        .await
        .ok()??;
    let mime = image_mime(&bytes)?;
    Some(format!("data:{mime};base64,{}", BASE64.encode(&bytes)))
}

async fn read_small_image(path: &Path) -> Option<Vec<u8>> {
    // Checked before opening: opening a FIFO for reading blocks until a writer appears.
    let metadata = tokio::fs::metadata(path).await.ok()?;
    if !metadata.is_file() || metadata.len() > MAX_ARTWORK_BYTES {
        return None;
    }
    let file = tokio::fs::File::open(path).await.ok()?;
    if !file.metadata().await.ok()?.is_file() {
        return None;
    }
    // Never trust the reported size (procfs/sysfs report 0 or 4096; files grow): read at
    // most one byte past the limit.
    let mut bytes = Vec::new();
    file.take(MAX_ARTWORK_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    (bytes.len() as u64 <= MAX_ARTWORK_BYTES).then_some(bytes)
}

/// Turns a raw `mpris:artUrl` into something a phone can load: `http(s)` and `data:` URLs
/// pass through, small local images become `data:` URLs, anything else is dropped.
async fn resolve_artwork(raw: Option<&str>) -> Option<String> {
    match artwork_source(raw?) {
        ArtworkSource::Url(url) => Some(url),
        ArtworkSource::File(path) => file_to_data_url(&path).await,
        ArtworkSource::Unsupported => None,
    }
}

// ---------------------------------------------------------------------------------------
// Matching players to streams

/// The parent pid from the contents of `/proc/<pid>/stat`. The command name in field 2
/// may contain spaces and parentheses, so parsing starts after the last `)`.
fn parse_stat_ppid(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    fields.next()?.parse().ok()
}

/// Up to [`MAX_ANCESTOR_DEPTH`] parent pids of `pid`, nearest first, stopping before init.
fn process_ancestors(pid: u32) -> Vec<u32> {
    let mut ancestors = Vec::new();
    let mut current = pid;
    while ancestors.len() < MAX_ANCESTOR_DEPTH {
        // procfs reads are served from kernel memory and do not block on disk.
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{current}/stat")) else {
            break;
        };
        match parse_stat_ppid(&stat) {
            Some(ppid) if ppid > 1 => {
                ancestors.push(ppid);
                current = ppid;
            }
            _ => break,
        }
    }
    ancestors
}

/// Lowercases and trims an app name and drops packaging suffixes, so `firefox-bin`,
/// `Firefox` and `firefox.desktop` compare equal.
fn normalize_name(name: &str) -> String {
    let mut name = name.trim().to_lowercase();
    for suffix in [".desktop", "-bin", ".bin", "-stable"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            if !stripped.is_empty() {
                name.truncate(stripped.len());
            }
        }
    }
    name
}

/// The bus-name suffix without a `.instance…` part: `firefox.instance_1_227` -> `firefox`.
fn player_suffix(suffix: &str) -> &str {
    suffix.find(".instance").map_or(suffix, |i| &suffix[..i])
}

/// Every normalized name a player goes by.
fn player_keys(player: &Player) -> Vec<String> {
    let mut keys = Vec::new();
    let mut add = |name: &str| {
        let name = normalize_name(name);
        if !name.is_empty() && !keys.contains(&name) {
            keys.push(name);
        }
    };
    if let Some(entry) = &player.desktop_entry {
        add(entry);
        // Reverse-DNS entries such as `org.gnome.Rhythmbox3`.
        if let Some((_, last)) = entry.rsplit_once('.') {
            add(last);
        }
    }
    if let Some(identity) = &player.identity {
        add(identity);
    }
    if let Some(suffix) = player.bus_name.strip_prefix(MPRIS_PREFIX) {
        let suffix = player_suffix(suffix);
        add(suffix);
        if let Some((first, _)) = suffix.split_once('.') {
            add(first);
        }
    }
    keys
}

fn state_rank(state: PlaybackState) -> u8 {
    match state {
        PlaybackState::Playing => 0,
        PlaybackState::Paused => 1,
        PlaybackState::Stopped => 2,
    }
}

/// Picks the best of several candidates: Playing over Paused over Stopped, then by bus
/// name so the choice is stable.
fn best<'a>(candidates: impl Iterator<Item = &'a Player>) -> Option<&'a Player> {
    candidates.min_by(|a, b| {
        state_rank(a.media.state)
            .cmp(&state_rank(b.media.state))
            .then_with(|| a.bus_name.cmp(&b.bus_name))
    })
}

/// Matches a stream to a player:
/// 1. a player whose pid is the stream's pid;
/// 2. a player whose pid is one of `ancestors` (the stream pid's parents, nearest first),
///    for browsers that play audio from a child process;
/// 3. a player any of whose names (desktop entry, identity, bus-name suffix) equals one of
///    `app_names`, ignoring case and packaging suffixes.
///
/// Ties go to the player that is playing.
pub fn match_player<'a>(
    players: &'a [Player],
    pid: Option<u32>,
    ancestors: &[u32],
    app_names: &[&str],
) -> Option<&'a Player> {
    if let Some(pid) = pid {
        for candidate in std::iter::once(pid).chain(ancestors.iter().copied()) {
            if let Some(player) = best(players.iter().filter(|p| p.pid == Some(candidate))) {
                return Some(player);
            }
        }
    }
    let names: Vec<String> = app_names
        .iter()
        .map(|n| normalize_name(n))
        .filter(|n| !n.is_empty())
        .collect();
    if names.is_empty() {
        return None;
    }
    best(
        players
            .iter()
            .filter(|p| player_keys(p).iter().any(|k| names.contains(k))),
    )
}

#[cfg(test)]
#[path = "mpris_tests.rs"]
mod tests;
