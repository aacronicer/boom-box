// SPDX-License-Identifier: Apache-2.0
//! Unit tests for the MPRIS module. Tests that need a real session bus are `#[ignore]`d:
//! `cargo test -p boombox-backend-linux --no-default-features -- --ignored --nocapture`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use zbus::wire::serialized::Context;
use zbus::wire::{Endian, Type};
use zbus::{Dict, ObjectPath};

use super::*;

// ---------------------------------------------------------------------------------------
// Helpers

/// Encodes properties in the D-Bus wire format and decodes them the way a reply or a
/// signal is decoded, so the tests see the same `Variant` shapes as real messages.
fn wire_properties(entries: Vec<(&'static str, Variant<'static>)>) -> Properties {
    let map: HashMap<&str, Variant<'static>> = entries.into_iter().collect();
    let data = zbus::wire::to_bytes(Context::new(Endian::Little, 0), &map).unwrap();
    let (properties, _) = data.deserialize::<Properties>().unwrap();
    properties
}

fn metadata(entries: Vec<(&'static str, Variant<'static>)>) -> Variant<'static> {
    let map: HashMap<&str, Variant<'static>> = entries.into_iter().collect();
    Variant::from(map)
}

fn strings(items: &[&'static str]) -> Variant<'static> {
    Variant::from(items.to_vec())
}

fn media(state: PlaybackState) -> MediaInfo {
    MediaInfo {
        title: None,
        artist: None,
        album: None,
        artwork_url: None,
        state,
        can_play: true,
        can_pause: true,
        can_next: false,
        can_previous: false,
    }
}

fn player(bus_suffix: &str, pid: Option<u32>, state: PlaybackState) -> Player {
    Player {
        bus_name: format!("{MPRIS_PREFIX}{bus_suffix}"),
        pid,
        identity: None,
        desktop_entry: None,
        media: media(state),
    }
}

fn named(mut p: Player, identity: Option<&str>, desktop_entry: Option<&str>) -> Player {
    p.identity = identity.map(str::to_owned);
    p.desktop_entry = desktop_entry.map(str::to_owned);
    p
}

/// A unique path in the system temp dir, removed on drop.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, contents: &[u8]) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("boombox-mpris-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }

    /// The `file://` URL of the file, with spaces percent-encoded.
    fn url(&self) -> String {
        format!("file://{}", self.0.display()).replace(' ', "%20")
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
const WEBP: &[u8] = b"RIFF\x24\0\0\0WEBPVP8 ";

// ---------------------------------------------------------------------------------------
// Metadata mapping

#[test]
fn maps_full_player_properties() {
    let properties = wire_properties(vec![
        (
            "Metadata",
            metadata(vec![
                (
                    "mpris:trackid",
                    Variant::from(ObjectPath::try_from("/org/mpris/MediaPlayer2/track/1").unwrap()),
                ),
                ("xesam:title", Variant::from("Dooron Dooron")),
                ("xesam:artist", strings(&["Paresh Pahuja", "The Voice Notes"])),
                ("xesam:album", Variant::from("Live")),
                ("mpris:artUrl", Variant::from("https://i.ytimg.com/vi/x/hq.jpg")),
                ("mpris:length", Variant::from(215_000_000i64)),
            ]),
        ),
        ("PlaybackStatus", Variant::from("Playing")),
        ("CanPlay", Variant::from(true)),
        ("CanPause", Variant::from(true)),
        ("CanGoNext", Variant::from(true)),
        ("CanGoPrevious", Variant::from(false)),
        ("CanControl", Variant::from(true)),
        ("Volume", Variant::from(1.0f64)),
    ]);
    let (media, raw_artwork) = media_from_properties(&properties);
    assert_eq!(
        media,
        MediaInfo {
            title: Some("Dooron Dooron".into()),
            artist: Some("Paresh Pahuja, The Voice Notes".into()),
            album: Some("Live".into()),
            artwork_url: None,
            state: PlaybackState::Playing,
            can_play: true,
            can_pause: true,
            can_next: true,
            can_previous: false,
        }
    );
    assert_eq!(raw_artwork.as_deref(), Some("https://i.ytimg.com/vi/x/hq.jpg"));
}

#[test]
fn artist_may_be_a_plain_string() {
    let properties = wire_properties(vec![(
        "Metadata",
        metadata(vec![("xesam:artist", Variant::from("Solo Artist"))]),
    )]);
    let (media, _) = media_from_properties(&properties);
    assert_eq!(media.artist.as_deref(), Some("Solo Artist"));
}

#[test]
fn empty_strings_become_none() {
    let properties = wire_properties(vec![(
        "Metadata",
        metadata(vec![
            ("xesam:title", Variant::from("  ")),
            ("xesam:artist", strings(&["", " "])),
            ("xesam:album", Variant::from("")),
            ("mpris:artUrl", Variant::from("")),
        ]),
    )]);
    let (media, raw_artwork) = media_from_properties(&properties);
    assert_eq!(media.title, None);
    assert_eq!(media.artist, None);
    assert_eq!(media.album, None);
    assert_eq!(raw_artwork, None);
}

#[test]
fn blank_artists_are_skipped_when_joining() {
    let properties = wire_properties(vec![(
        "Metadata",
        metadata(vec![("xesam:artist", strings(&["A", "", "B"]))]),
    )]);
    let (media, _) = media_from_properties(&properties);
    assert_eq!(media.artist.as_deref(), Some("A, B"));
}

#[test]
fn missing_properties_mean_stopped_and_no_controls() {
    let (media, raw_artwork) = media_from_properties(&Properties::new());
    assert_eq!(media, media_none());
    assert_eq!(raw_artwork, None);
}

fn media_none() -> MediaInfo {
    MediaInfo {
        title: None,
        artist: None,
        album: None,
        artwork_url: None,
        state: PlaybackState::Stopped,
        can_play: false,
        can_pause: false,
        can_next: false,
        can_previous: false,
    }
}

#[test]
fn can_control_false_disables_every_control() {
    let properties = wire_properties(vec![
        ("PlaybackStatus", Variant::from("Playing")),
        ("CanPlay", Variant::from(true)),
        ("CanPause", Variant::from(true)),
        ("CanGoNext", Variant::from(true)),
        ("CanGoPrevious", Variant::from(true)),
        ("CanControl", Variant::from(false)),
    ]);
    let (media, _) = media_from_properties(&properties);
    assert_eq!(media.state, PlaybackState::Playing);
    assert!(!media.can_play && !media.can_pause && !media.can_next && !media.can_previous);
}

#[test]
fn maps_playback_status() {
    for (status, expected) in [
        ("Playing", PlaybackState::Playing),
        ("Paused", PlaybackState::Paused),
        ("Stopped", PlaybackState::Stopped),
        ("Buffering", PlaybackState::Stopped),
    ] {
        let properties = wire_properties(vec![("PlaybackStatus", Variant::from(status))]);
        assert_eq!(media_from_properties(&properties).0.state, expected, "{status}");
    }
}

#[test]
fn wrong_types_are_ignored() {
    let properties = wire_properties(vec![
        ("Metadata", Variant::from("not a dict")),
        ("PlaybackStatus", Variant::from(1u32)),
        ("CanPlay", Variant::from("yes")),
    ]);
    assert_eq!(media_from_properties(&properties).0, media_none());

    let properties = wire_properties(vec![(
        "Metadata",
        metadata(vec![("xesam:title", Variant::from(7u32))]),
    )]);
    assert_eq!(media_from_properties(&properties).0.title, None);
}

#[test]
fn parses_directly_built_and_nested_variants() {
    // Values built in memory rather than decoded: a dict of variants, double-wrapped.
    let mut dict = Dict::new(<&str>::SIGNATURE, Variant::SIGNATURE);
    dict.add("xesam:title", Variant::new(Variant::from("Nested"))).unwrap();
    let value = Variant::Variant(Box::new(Variant::Dict(dict)));
    assert_eq!(parse_metadata(&value).title.as_deref(), Some("Nested"));
    assert_eq!(
        variant_str(&Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::from("x")))))),
        Some("x")
    );
}

#[test]
fn reads_root_properties() {
    let root = wire_properties(vec![
        ("Identity", Variant::from("Mozilla Firefox")),
        ("DesktopEntry", Variant::from("firefox")),
        ("CanRaise", Variant::from(true)),
    ]);
    assert_eq!(property_string(&root, "Identity").as_deref(), Some("Mozilla Firefox"));
    assert_eq!(property_string(&root, "DesktopEntry").as_deref(), Some("firefox"));
    assert_eq!(property_string(&root, "Missing"), None);
}

#[test]
fn relevant_changes() {
    let changed = |keys: &[&'static str]| {
        wire_properties(keys.iter().map(|k| (*k, Variant::from(true))).collect())
    };
    assert!(!is_relevant_change(&changed(&["Volume"]), &[]));
    assert!(!is_relevant_change(&changed(&[]), &["Rate".into()]));
    assert!(is_relevant_change(&changed(&["Metadata"]), &[]));
    assert!(is_relevant_change(&changed(&["Volume", "CanGoNext"]), &[]));
    assert!(is_relevant_change(&changed(&[]), &["PlaybackStatus".into()]));
    assert!(is_relevant_change(&changed(&[]), &["Metadata".into()]));
}

#[test]
fn player_names() {
    assert!(is_player_name("org.mpris.MediaPlayer2.firefox.instance_1_227"));
    assert!(is_player_name("org.mpris.MediaPlayer2.spotify"));
    assert!(!is_player_name("org.mpris.MediaPlayer2.playerctld"));
    assert!(!is_player_name("org.mpris.MediaPlayer2"));
    assert!(!is_player_name("org.mpris.MediaPlayer2."));
    assert!(!is_player_name("org.freedesktop.Notifications"));
    assert!(!is_player_name(":1.227"));
}

// ---------------------------------------------------------------------------------------
// Artwork

#[test]
fn artwork_sources() {
    let url = |s: &str| ArtworkSource::Url(s.to_owned());
    let file = |s: &str| ArtworkSource::File(PathBuf::from(s));
    assert_eq!(artwork_source("https://i.scdn.co/image/ab67"), url("https://i.scdn.co/image/ab67"));
    assert_eq!(artwork_source("http://example.com/a.png"), url("http://example.com/a.png"));
    assert_eq!(artwork_source("HTTPS://EXAMPLE.COM/A"), url("HTTPS://EXAMPLE.COM/A"));
    assert_eq!(artwork_source("data:image/png;base64,AAAA"), url("data:image/png;base64,AAAA"));
    assert_eq!(artwork_source(" https://x/y "), url("https://x/y"));
    assert_eq!(
        artwork_source("file:///home/u/.mozilla/firefox/firefox-mpris/13019_5.png"),
        file("/home/u/.mozilla/firefox/firefox-mpris/13019_5.png")
    );
    assert_eq!(artwork_source("file:///tmp/a%20b%2Fc.png"), file("/tmp/a b/c.png"));
    assert_eq!(artwork_source("FILE:///tmp/x.png"), file("/tmp/x.png"));
    assert_eq!(artwork_source("file://localhost/tmp/x.png"), file("/tmp/x.png"));
    assert_eq!(artwork_source("file://otherhost/tmp/x.png"), ArtworkSource::Unsupported);
    assert_eq!(artwork_source("/tmp/bare path.png"), file("/tmp/bare path.png"));
    assert_eq!(artwork_source("ftp://example.com/a.png"), ArtworkSource::Unsupported);
    assert_eq!(artwork_source("relative.png"), ArtworkSource::Unsupported);
}

#[test]
fn artwork_source_does_not_panic_on_multibyte_hosts() {
    // Byte 9 after `file://` falls inside `é`: slicing there used to panic.
    assert_eq!(artwork_source("file://12345678é/x.png"), ArtworkSource::Unsupported);
    assert_eq!(artwork_source("file://localhosté/x.png"), ArtworkSource::Unsupported);
    assert_eq!(artwork_source("file://é"), ArtworkSource::Unsupported);
    assert_eq!(
        artwork_source("file://localhost/caf%C3%A9/é.png"),
        ArtworkSource::File(PathBuf::from("/café/é.png"))
    );
}

#[test]
fn percent_decoding() {
    assert_eq!(percent_decode("/a%20b"), b"/a b");
    assert_eq!(percent_decode("/%e2%9c%93"), "/\u{2713}".as_bytes());
    assert_eq!(percent_decode("/%FF"), b"/\xFF");
    assert_eq!(percent_decode("/100%"), b"/100%");
    assert_eq!(percent_decode("/%zz%2"), b"/%zz%2");
    assert_eq!(percent_decode("/%%41"), b"/%A");
}

#[test]
fn sniffs_image_types() {
    assert_eq!(image_mime(PNG), Some("image/png"));
    assert_eq!(image_mime(JPEG), Some("image/jpeg"));
    assert_eq!(image_mime(WEBP), Some("image/webp"));
    assert_eq!(image_mime(b"RIFF\0\0\0\0WAVEfmt "), None);
    assert_eq!(image_mime(b"GIF89a"), None);
    assert_eq!(image_mime(b""), None);
}

#[tokio::test]
async fn inlines_small_local_images() {
    for (bytes, mime) in [(PNG, "image/png"), (JPEG, "image/jpeg"), (WEBP, "image/webp")] {
        let file = TempFile::new("cover art.img", bytes);
        let resolved = resolve_artwork(Some(&file.url())).await.unwrap();
        assert_eq!(resolved, format!("data:{mime};base64,{}", BASE64.encode(bytes)));
    }
}

#[tokio::test]
async fn artwork_size_limit() {
    let mut at_limit = PNG.to_vec();
    at_limit.resize(MAX_ARTWORK_BYTES as usize, 0);
    let file = TempFile::new("limit.png", &at_limit);
    assert!(resolve_artwork(Some(&file.url())).await.is_some());

    at_limit.push(0);
    let file = TempFile::new("over.png", &at_limit);
    assert_eq!(resolve_artwork(Some(&file.url())).await, None);
}

#[tokio::test]
async fn drops_unusable_artwork() {
    let text = TempFile::new("notes.txt", b"not an image");
    assert_eq!(resolve_artwork(Some(&text.url())).await, None);
    let dir_url = format!("file://{}", text.0.parent().unwrap().display());
    assert_eq!(resolve_artwork(Some(&dir_url)).await, None);
    assert_eq!(resolve_artwork(Some("file:///nonexistent/boombox/cover.png")).await, None);
    assert_eq!(resolve_artwork(Some("ftp://example.com/a.png")).await, None);
    assert_eq!(resolve_artwork(None).await, None);
}

#[tokio::test]
async fn drops_special_files_without_blocking() {
    // procfs reports size 0 whatever the contents; the bounded read must still cope.
    assert_eq!(resolve_artwork(Some("/proc/self/status")).await, None);
    assert_eq!(resolve_artwork(Some("/dev/zero")).await, None);
    // Opening a FIFO for reading would block until a writer appears.
    let dir = TempFile::new("placeholder", b"");
    let fifo = dir.0.with_file_name("cover.png");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if made.is_ok_and(|s| s.success()) {
        let url = format!("file://{}", fifo.display());
        let resolved = tokio::time::timeout(Duration::from_secs(5), resolve_artwork(Some(&url)));
        assert_eq!(resolved.await.expect("FIFO artwork must not block"), None);
    }
}

#[tokio::test]
async fn passes_remote_artwork_through() {
    let url = "https://i.scdn.co/image/ab67616d0000b273";
    assert_eq!(resolve_artwork(Some(url)).await.as_deref(), Some(url));
    let data = "data:image/png;base64,iVBORw0KGgo=";
    assert_eq!(resolve_artwork(Some(data)).await.as_deref(), Some(data));
}

// ---------------------------------------------------------------------------------------
// Process tree

#[test]
fn parses_stat_ppid() {
    assert_eq!(parse_stat_ppid("13019 (firefox-bin) S 2401 13019 13019 0 -1"), Some(2401));
    // Firefox content processes have spaces in the command name.
    assert_eq!(parse_stat_ppid("13278 (Isolated Web Co) S 13019 13019 13019 0"), Some(13019));
    assert_eq!(parse_stat_ppid("7 (a) b) (c)) R 42 7 7"), Some(42));
    assert_eq!(parse_stat_ppid("7 (truncated"), None);
    assert_eq!(parse_stat_ppid("7 (x) S"), None);
    assert_eq!(parse_stat_ppid("7 (x) S notanumber"), None);
}

#[test]
fn walks_own_ancestors() {
    let ancestors = process_ancestors(std::process::id());
    let parent = std::os::unix::process::parent_id();
    if parent > 1 {
        assert_eq!(ancestors.first(), Some(&parent));
    }
    assert!(ancestors.len() <= MAX_ANCESTOR_DEPTH);
    assert!(!ancestors.contains(&1));
    assert!(process_ancestors(u32::MAX).is_empty());
}

// ---------------------------------------------------------------------------------------
// Matching

#[test]
fn normalizes_names() {
    assert_eq!(normalize_name(" Firefox "), "firefox");
    assert_eq!(normalize_name("firefox-bin"), "firefox");
    assert_eq!(normalize_name("firefox.desktop"), "firefox");
    assert_eq!(normalize_name("google-chrome-stable"), "google-chrome");
    assert_eq!(normalize_name("-bin"), "-bin");
    assert_eq!(normalize_name(""), "");
}

#[test]
fn strips_instance_suffixes() {
    assert_eq!(player_suffix("firefox.instance_1_227"), "firefox");
    assert_eq!(player_suffix("chromium.instance12345"), "chromium");
    assert_eq!(player_suffix("vlc"), "vlc");
}

#[test]
fn player_keys_cover_every_name() {
    let p = named(
        player("rhythmbox.instance7", Some(1), PlaybackState::Playing),
        Some("Rhythmbox"),
        Some("org.gnome.Rhythmbox3"),
    );
    assert_eq!(player_keys(&p), vec!["org.gnome.rhythmbox3", "rhythmbox3", "rhythmbox"]);
}

#[test]
fn matches_exact_pid_first() {
    let players = vec![
        named(player("firefox.instance_1_227", Some(13019), PlaybackState::Paused), Some("Mozilla Firefox"), Some("firefox")),
        named(player("spotify", Some(500), PlaybackState::Playing), Some("Spotify"), Some("spotify")),
    ];
    // Pid wins even though the name points at Spotify.
    let found = match_player(&players, Some(13019), &[], &["spotify"]).unwrap();
    assert_eq!(found.bus_name, players[0].bus_name);
}

#[test]
fn matches_ancestor_pid_nearest_first() {
    let players = vec![
        player("a", Some(100), PlaybackState::Playing),
        player("b", Some(200), PlaybackState::Playing),
    ];
    // Stream pid 300 -> parent 200 -> grandparent 100.
    let found = match_player(&players, Some(300), &[200, 100], &[]).unwrap();
    assert_eq!(found.bus_name, players[1].bus_name);
    let found = match_player(&players, Some(300), &[999, 100], &[]).unwrap();
    assert_eq!(found.bus_name, players[0].bus_name);
}

#[test]
fn falls_back_to_names_when_pid_does_not_match() {
    let players = vec![named(player("spotify", Some(500), PlaybackState::Playing), Some("Spotify"), Some("spotify"))];
    let found = match_player(&players, Some(42), &[1000], &["spotify"]).unwrap();
    assert_eq!(found.bus_name, players[0].bus_name);
    assert!(match_player(&players, Some(42), &[], &[]).is_none());
}

#[test]
fn matches_names_case_insensitively() {
    let firefox = named(
        player("firefox.instance_1_227", None, PlaybackState::Playing),
        Some("Mozilla Firefox"),
        Some("firefox"),
    );
    let chrome = named(
        player("chromium.instance4242", None, PlaybackState::Playing),
        Some("Google Chrome"),
        Some("google-chrome"),
    );
    let vlc = named(player("vlc", None, PlaybackState::Playing), Some("VLC media player"), None);
    let players = vec![firefox, chrome, vlc];
    let find = |names: &[&str]| match_player(&players, None, &[], names).map(|p| p.bus_name.as_str());

    // PipeWire application.name / application.process.binary values.
    assert_eq!(find(&["Firefox"]), Some(players[0].bus_name.as_str()));
    assert_eq!(find(&["firefox-bin"]), Some(players[0].bus_name.as_str()));
    assert_eq!(find(&["MOZILLA FIREFOX"]), Some(players[0].bus_name.as_str()));
    assert_eq!(find(&["Google Chrome", "chrome"]), Some(players[1].bus_name.as_str()));
    assert_eq!(find(&["google-chrome-stable"]), Some(players[1].bus_name.as_str()));
    assert_eq!(find(&["Chromium"]), Some(players[1].bus_name.as_str()));
    assert_eq!(find(&["vlc"]), Some(players[2].bus_name.as_str()));
    assert_eq!(find(&["VLC media player"]), Some(players[2].bus_name.as_str()));
    // No substring matches.
    assert_eq!(find(&["fire"]), None);
    assert_eq!(find(&["mpv"]), None);
    assert_eq!(find(&[]), None);
    assert_eq!(find(&["", "  "]), None);
}

#[test]
fn ties_prefer_playing_then_bus_name() {
    let players = vec![
        player("vlc.instance1", Some(7), PlaybackState::Stopped),
        player("vlc.instance2", Some(7), PlaybackState::Playing),
        player("vlc.instance3", Some(7), PlaybackState::Paused),
    ];
    let by_pid = match_player(&players, Some(7), &[], &[]).unwrap();
    assert_eq!(by_pid.bus_name, players[1].bus_name);
    let by_name = match_player(&players, None, &[], &["vlc"]).unwrap();
    assert_eq!(by_name.bus_name, players[1].bus_name);

    let paused = vec![
        player("vlc.instance9", None, PlaybackState::Paused),
        player("vlc.instance8", None, PlaybackState::Paused),
    ];
    let found = match_player(&paused, None, &[], &["vlc"]).unwrap();
    assert_eq!(found.bus_name, paused[1].bus_name);
}

#[test]
fn players_without_pid_only_match_by_name() {
    let players = vec![player("spotify", None, PlaybackState::Playing)];
    assert!(match_player(&players, Some(1234), &[], &[]).is_none());
    assert!(match_player(&players, Some(1234), &[], &["Spotify"]).is_some());
}

// ---------------------------------------------------------------------------------------
// Player state bookkeeping

const OWNER: &str = ":1.10";

fn state_with_owner(name: &str) -> State {
    let mut state = State::default();
    state.set_owner(name, OWNER);
    state
}

fn titled(title: &str) -> Player {
    let mut p = player("vlc", Some(7), PlaybackState::Playing);
    p.media.title = Some(title.to_owned());
    p
}

#[test]
fn commit_stores_and_reports_changes_only() {
    let p = titled("One");
    let mut state = state_with_owner(&p.bus_name);
    let (g1, known, raw) = state.begin_read(&p.bus_name);
    assert_eq!((known, raw), (None, None));
    assert!(state.commit(OWNER, g1, &p, Some("https://a/1.png".into())));
    // The same player again is not a change.
    let (g2, known, raw) = state.begin_read(&p.bus_name);
    assert_eq!(known.as_ref(), Some(&p));
    assert_eq!(raw.as_deref(), Some("https://a/1.png"));
    assert!(!state.commit(OWNER, g2, &p, Some("https://a/1.png".into())));
    assert_eq!(state.players.get(&p.bus_name), Some(&p));
}

#[test]
fn stale_reads_never_overwrite_newer_ones() {
    let (old, new) = (titled("Old"), titled("New"));
    let mut state = state_with_owner(&old.bus_name);
    let (g_old, ..) = state.begin_read(&old.bus_name);
    let (g_new, ..) = state.begin_read(&old.bus_name);
    assert!(state.commit(OWNER, g_new, &new, None));
    assert!(!state.commit(OWNER, g_old, &old, None));
    assert_eq!(state.players.get(&new.bus_name), Some(&new));
}

#[test]
fn a_failed_newer_read_does_not_discard_an_older_one() {
    let p = titled("One");
    let mut state = state_with_owner(&p.bus_name);
    let (g_first, ..) = state.begin_read(&p.bus_name);
    // A second read starts (say, on PropertiesChanged) and then times out: never commits.
    let _ = state.begin_read(&p.bus_name);
    assert!(state.commit(OWNER, g_first, &p, None));
    assert_eq!(state.players.get(&p.bus_name), Some(&p));
}

#[test]
fn reads_for_a_previous_owner_are_dropped() {
    let p = titled("One");
    let mut state = state_with_owner(&p.bus_name);
    let (g, ..) = state.begin_read(&p.bus_name);
    // The player restarts under a new unique name while the read is in flight.
    assert!(!state.set_owner(&p.bus_name, ":1.11"));
    assert!(!state.commit(OWNER, g, &p, None));
    assert!(state.players.is_empty());
    // And a vanished player is gone for good.
    let (g, ..) = state.begin_read(&p.bus_name);
    assert!(state.commit(":1.11", g, &p, Some("https://a/1.png".into())));
    assert!(state.set_owner(&p.bus_name, ""));
    assert!(state.players.is_empty() && state.owners.is_empty() && state.raw_artwork.is_empty());
    let (g, ..) = state.begin_read(&p.bus_name);
    assert!(!state.commit(":1.11", g, &p, None));
}

#[test]
fn connect_future_is_send() {
    // The PipeWire backend spawns it on tokio.
    fn assert_send<T: Send>(_: &T) {}
    let connect = MediaSessions::connect();
    assert_send(&connect);
    let sessions: Option<MediaSessions> = None;
    if let Some(s) = &sessions {
        assert_send(&s.control("x", MediaAction::Play));
    }
}

// ---------------------------------------------------------------------------------------
// Live session bus (ignored: needs a desktop session)

#[tokio::test]
#[ignore = "needs a D-Bus session bus"]
async fn live_session_bus_players() {
    let sessions = MediaSessions::connect().await.expect("connect to the session bus");
    let players = sessions.players();
    println!("{} MPRIS player(s):", players.len());
    for p in &players {
        let mut shown = p.clone();
        if let Some(url) = &mut shown.media.artwork_url {
            if url.len() > 60 {
                *url = format!("{}... ({} bytes)", &url[..60], url.len());
            }
        }
        println!("{shown:#?}");
        let ancestors = p.pid.map(process_ancestors).unwrap_or_default();
        println!("  ancestors of pid {:?}: {ancestors:?}", p.pid);
        let by_pid = sessions.find(p.pid, &[]).map(|p| p.bus_name);
        println!("  find(pid) -> {by_pid:?}");
    }
    if let (Ok(pid), Ok(names)) = (std::env::var("BOOMBOX_FIND_PID"), std::env::var("BOOMBOX_FIND_NAMES")) {
        let pid = pid.parse().ok();
        let names: Vec<&str> = names.split(',').collect();
        let found = sessions.find(pid, &names).map(|p| p.bus_name);
        println!("find({pid:?}, {names:?}) -> {found:?}");
    }
}

/// Plays a fake MPRIS player on the session bus and checks that it shows up, changes,
/// takes commands and disappears.
#[tokio::test]
#[ignore = "needs a D-Bus session bus"]
async fn live_fake_player_round_trip() {
    use std::sync::Arc;
    use tokio::sync::Mutex as AsyncMutex;
    use tokio::time::timeout;

    let service = Connection::session().await.unwrap();
    let bus_name = format!("{MPRIS_PREFIX}boomboxtest.instance{}", std::process::id());
    let status = Arc::new(AsyncMutex::new("Paused"));
    let calls = Arc::new(AsyncMutex::new(Vec::<String>::new()));

    // Answer GetAll and record player commands; there is no object server in this build.
    let mut incoming = MessageStream::from(&service);
    let responder = {
        let (service, status, calls) = (service.clone(), status.clone(), calls.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = incoming.next().await {
                if msg.message_type() != MessageType::MethodCall {
                    continue;
                }
                let header = msg.header();
                let member = header.member().map(|m| m.as_str().to_owned()).unwrap_or_default();
                if member == "GetAll" {
                    let interface: String = msg.body().deserialize().unwrap();
                    let mut props: HashMap<&str, Variant<'_>> = HashMap::new();
                    if interface == ROOT_IFACE {
                        props.insert("Identity", Variant::from("Boom Box Test"));
                        props.insert("DesktopEntry", Variant::from("boomboxtest"));
                    } else {
                        let meta: HashMap<&str, Variant<'_>> =
                            [("xesam:title", Variant::from("Test Song"))].into_iter().collect();
                        props.insert("Metadata", Variant::from(meta));
                        props.insert("PlaybackStatus", Variant::from(*status.lock().await));
                        props.insert("CanPlay", Variant::from(true));
                        props.insert("CanPause", Variant::from(true));
                    }
                    service.reply(&header, &props).await.unwrap();
                } else if header.interface().is_some_and(|i| i.as_str() == PLAYER_IFACE) {
                    calls.lock().await.push(member);
                    service.reply(&header, &()).await.unwrap();
                } else {
                    // Other desktop clients (media applets) probe new players too.
                    let error = "org.freedesktop.DBus.Error.UnknownMethod";
                    service.reply_error(&header, error, &"not implemented").await.unwrap();
                }
            }
        })
    };

    let sessions = MediaSessions::connect().await.unwrap();
    let mut events = sessions.subscribe();
    service.request_name(bus_name.as_str()).await.unwrap();

    let next_event = async |events: &mut broadcast::Receiver<MediaEvent>| loop {
        match timeout(Duration::from_secs(5), events.recv()).await.expect("event in time").unwrap() {
            MediaEvent::Changed(p) if p.bus_name == bus_name => break MediaEvent::Changed(p),
            MediaEvent::Removed { bus_name: b } if b == bus_name => break MediaEvent::Removed { bus_name: b },
            _ => {}
        }
    };

    let MediaEvent::Changed(appeared) = next_event(&mut events).await else { panic!("expected Changed") };
    assert_eq!(appeared.pid, Some(std::process::id()));
    assert_eq!(appeared.identity.as_deref(), Some("Boom Box Test"));
    assert_eq!(appeared.media.title.as_deref(), Some("Test Song"));
    assert_eq!(appeared.media.state, PlaybackState::Paused);
    assert_eq!(sessions.find(Some(std::process::id()), &[]).map(|p| p.bus_name), Some(bus_name.clone()));
    assert_eq!(sessions.find(None, &["boomboxtest"]).map(|p| p.bus_name), Some(bus_name.clone()));

    // Invalidate PlaybackStatus without sending a value: the module must re-read.
    *status.lock().await = "Playing";
    let changed: HashMap<&str, Variant<'_>> = HashMap::new();
    service
        .emit_signal(
            None::<&str>,
            MPRIS_PATH,
            PROPERTIES_IFACE,
            "PropertiesChanged",
            &(PLAYER_IFACE, changed, vec!["PlaybackStatus"]),
        )
        .await
        .unwrap();
    let MediaEvent::Changed(playing) = next_event(&mut events).await else { panic!("expected Changed") };
    assert_eq!(playing.media.state, PlaybackState::Playing);

    sessions.control(&bus_name, MediaAction::PlayPause).await.unwrap();
    sessions.control(&bus_name, MediaAction::Next).await.unwrap();
    assert_eq!(*calls.lock().await, vec!["PlayPause".to_owned(), "Next".to_owned()]);
    // Commands only ever go to MPRIS players.
    assert!(sessions.control(DBUS_NAME, MediaAction::Play).await.is_err());
    assert!(sessions.control("not a bus name", MediaAction::Play).await.is_err());

    service.release_name(bus_name.as_str()).await.unwrap();
    let MediaEvent::Removed { .. } = next_event(&mut events).await else { panic!("expected Removed") };
    assert!(sessions.players().iter().all(|p| p.bus_name != bus_name));
    responder.abort();
}
