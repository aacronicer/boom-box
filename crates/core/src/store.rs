// SPDX-License-Identifier: Apache-2.0
//! Local SQLite database: saved routes, remembered devices, settings and paired clients.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{AppId, DeviceId, DeviceKind, SavedRoute, normalize_devices};

pub type StoreResult<T> = Result<T, rusqlite::Error>;

/// A device seen at least once, remembered so routes can target it while offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDevice {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
}

/// A client (phone or desktop window) holding a long-lived token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedClient {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_seen: i64,
}

const SETTING_FALLBACK: &str = "fallback_device_id";

/// Remembered devices unseen this long are forgotten, unless a saved route or
/// the fallback still points at them.
const FORGET_DEVICES_AFTER_SECS: i64 = 30 * 24 * 60 * 60;

/// Thread-safe handle to the database. Calls are short and synchronous.
pub struct Store {
    conn: Mutex<Connection>,
}

const MIGRATIONS: &[&str] = &[
    // v1
    "CREATE TABLE routes (
        app_id     TEXT PRIMARY KEY,
        app_name   TEXT NOT NULL,
        device_id  TEXT NOT NULL,
        volume     INTEGER,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE devices (
        id        TEXT PRIMARY KEY,
        name      TEXT NOT NULL,
        kind      TEXT NOT NULL,
        last_seen INTEGER NOT NULL
    );
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE clients (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        token_hash TEXT NOT NULL UNIQUE,
        name       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        last_seen  INTEGER NOT NULL
    );",
    // v2: a route can target several devices. `device_ids` is a JSON array;
    // `device_id` keeps the first one for older readers.
    "ALTER TABLE routes ADD COLUMN device_ids TEXT;
     UPDATE routes SET device_ids = json_array(device_id);",
];

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn kind_to_str(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Bluetooth => "bluetooth",
        DeviceKind::Wired => "wired",
        DeviceKind::Usb => "usb",
        DeviceKind::Hdmi => "hdmi",
        DeviceKind::Network => "network",
        DeviceKind::Virtual => "virtual",
        DeviceKind::Other => "other",
    }
}

fn kind_from_str(s: &str) -> DeviceKind {
    match s {
        "bluetooth" => DeviceKind::Bluetooth,
        "wired" => DeviceKind::Wired,
        "usb" => DeviceKind::Usb,
        "hdmi" => DeviceKind::Hdmi,
        "network" => DeviceKind::Network,
        "virtual" => DeviceKind::Virtual,
        _ => DeviceKind::Other,
    }
}

impl Store {
    /// Opens (creating if needed) the database file and runs migrations.
    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> StoreResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> StoreResult<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        let store = Self { conn: Mutex::new(conn) };
        store.prune_devices(now() - FORGET_DEVICES_AFTER_SECS)?;
        Ok(store)
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock cannot leave SQLite inconsistent, so recover.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- routes ----

    pub fn routes(&self) -> StoreResult<Vec<SavedRoute>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT app_id, app_name, device_id, device_ids, volume FROM routes ORDER BY app_id")?;
        let rows = stmt.query_map([], |r| {
            let first = DeviceId(r.get(2)?);
            let device_ids = r
                .get::<_, Option<String>>(3)?
                .and_then(|json| serde_json::from_str::<Vec<DeviceId>>(&json).ok())
                .map(normalize_devices)
                .filter(|ids| !ids.is_empty())
                .unwrap_or_else(|| vec![first]);
            Ok(SavedRoute {
                app_id: AppId(r.get(0)?),
                app_name: r.get(1)?,
                device_ids,
                volume: r.get::<_, Option<u8>>(4)?,
            })
        })?;
        rows.collect()
    }

    /// Saves a route. `device_ids` must not be empty.
    pub fn save_route(&self, route: &SavedRoute) -> StoreResult<()> {
        let ids = normalize_devices(route.device_ids.clone());
        let first = ids.first().map(|d| d.0.clone()).unwrap_or_default();
        let json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into());
        self.conn().execute(
            "INSERT INTO routes (app_id, app_name, device_id, device_ids, volume, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(app_id) DO UPDATE SET
               app_name = excluded.app_name, device_id = excluded.device_id,
               device_ids = excluded.device_ids,
               volume = excluded.volume, updated_at = excluded.updated_at",
            params![route.app_id.0, route.app_name, first, json, route.volume, now()],
        )?;
        Ok(())
    }

    /// Returns true if a route was deleted.
    pub fn delete_route(&self, app_id: &AppId) -> StoreResult<bool> {
        Ok(self.conn().execute("DELETE FROM routes WHERE app_id = ?1", [&app_id.0])? > 0)
    }

    // ---- devices ----

    pub fn known_devices(&self) -> StoreResult<Vec<KnownDevice>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, name, kind FROM devices ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok(KnownDevice {
                id: DeviceId(r.get(0)?),
                name: r.get(1)?,
                kind: kind_from_str(&r.get::<_, String>(2)?),
            })
        })?;
        rows.collect()
    }

    /// Forgets Boom Box's internal outputs (remembered by older versions) and
    /// devices last seen before `seen_before` that nothing refers to any more.
    /// Returns how many were removed.
    pub fn prune_devices(&self, seen_before: i64) -> StoreResult<usize> {
        let conn = self.conn();
        let internal = format!("{}%", crate::model::INTERNAL_DEVICE_PREFIX);
        let n = conn.execute(
            "DELETE FROM devices WHERE id LIKE ?1 ESCAPE '\\'
               OR (last_seen < ?2
                   AND id NOT IN (SELECT value FROM settings WHERE key = ?3)
                   AND NOT EXISTS (
                     SELECT 1 FROM routes, json_each(routes.device_ids)
                     WHERE json_each.value = devices.id))",
            params![internal.replace('_', "\\_"), seen_before, SETTING_FALLBACK],
        )?;
        Ok(n)
    }

    pub fn remember_device(&self, device: &KnownDevice) -> StoreResult<()> {
        self.conn().execute(
            "INSERT INTO devices (id, name, kind, last_seen) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name, kind = excluded.kind, last_seen = excluded.last_seen",
            params![device.id.0, device.name, kind_to_str(device.kind), now()],
        )?;
        Ok(())
    }

    // ---- settings ----

    pub fn fallback_device(&self) -> StoreResult<Option<DeviceId>> {
        Ok(self.setting(SETTING_FALLBACK)?.map(DeviceId))
    }

    pub fn set_fallback_device(&self, device: Option<&DeviceId>) -> StoreResult<()> {
        self.set_setting(SETTING_FALLBACK, device.map(|d| d.0.as_str()))
    }

    pub fn setting(&self, key: &str) -> StoreResult<Option<String>> {
        self.conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()
    }

    /// `None` deletes the setting.
    pub fn set_setting(&self, key: &str, value: Option<&str>) -> StoreResult<()> {
        let conn = self.conn();
        match value {
            Some(v) => conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, v],
            )?,
            None => conn.execute("DELETE FROM settings WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    // ---- paired clients ----
    // Only token *hashes* are stored; hashing is the API layer's job.

    pub fn add_client(&self, token_hash: &str, name: &str) -> StoreResult<i64> {
        let conn = self.conn();
        let t = now();
        conn.execute(
            "INSERT INTO clients (token_hash, name, created_at, last_seen) VALUES (?1, ?2, ?3, ?3)",
            params![token_hash, name, t],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Looks up a client by token hash and bumps its `last_seen`.
    pub fn client_by_token_hash(&self, token_hash: &str) -> StoreResult<Option<PairedClient>> {
        let conn = self.conn();
        let client = conn
            .query_row(
                "SELECT id, name, created_at, last_seen FROM clients WHERE token_hash = ?1",
                [token_hash],
                |r| {
                    Ok(PairedClient {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        created_at: r.get(2)?,
                        last_seen: r.get(3)?,
                    })
                },
            )
            .optional()?;
        if let Some(c) = &client {
            conn.execute("UPDATE clients SET last_seen = ?1 WHERE id = ?2", params![now(), c.id])?;
        }
        Ok(client)
    }

    pub fn clients(&self) -> StoreResult<Vec<PairedClient>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT id, name, created_at, last_seen FROM clients ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(PairedClient {
                id: r.get(0)?,
                name: r.get(1)?,
                created_at: r.get(2)?,
                last_seen: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn remove_client(&self, id: i64) -> StoreResult<bool> {
        Ok(self.conn().execute("DELETE FROM clients WHERE id = ?1", [id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_roundtrip() {
        let s = Store::open_in_memory().unwrap();
        let r = SavedRoute {
            app_id: "spotify".into(),
            app_name: "Spotify".into(),
            device_ids: vec!["bluez_output.jbl".into()],
            volume: Some(70),
        };
        s.save_route(&r).unwrap();
        assert_eq!(s.routes().unwrap(), vec![r.clone()]);
        let r2 = SavedRoute {
            device_ids: vec!["bluez_output.jbl".into(), "alsa_output.pci".into()],
            volume: None,
            ..r
        };
        s.save_route(&r2).unwrap();
        let mut want = r2.clone();
        want.device_ids = normalize_devices(want.device_ids);
        assert_eq!(s.routes().unwrap(), vec![want]);
        assert!(s.delete_route(&"spotify".into()).unwrap());
        assert!(s.routes().unwrap().is_empty());
    }

    #[test]
    fn settings_and_clients() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.fallback_device().unwrap(), None);
        s.set_fallback_device(Some(&"alsa".into())).unwrap();
        assert_eq!(s.fallback_device().unwrap(), Some("alsa".into()));
        s.set_fallback_device(None).unwrap();
        assert_eq!(s.fallback_device().unwrap(), None);

        let id = s.add_client("hash1", "Pixel").unwrap();
        assert_eq!(s.client_by_token_hash("hash1").unwrap().unwrap().name, "Pixel");
        assert!(s.client_by_token_hash("nope").unwrap().is_none());
        assert!(s.remove_client(id).unwrap());
        assert!(s.clients().unwrap().is_empty());
    }

    #[test]
    fn v1_routes_migrate_to_device_sets() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO routes (app_id, app_name, device_id, volume, updated_at)
             VALUES ('spotify', 'Spotify', 'bluez_output.jbl', 60, 0)",
            [],
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let routes = s.routes().unwrap();
        assert_eq!(routes[0].device_ids, vec![DeviceId::from("bluez_output.jbl")]);
        assert_eq!(routes[0].volume, Some(60));
    }

    #[test]
    fn pruning_forgets_internal_and_stale_unused_devices() {
        let s = Store::open_in_memory().unwrap();
        let dev = |id: &str| KnownDevice { id: id.into(), name: id.into(), kind: DeviceKind::Virtual };
        for id in ["boombox.group.abc", "old.unused", "old.routed", "old.fallback", "fresh"] {
            s.remember_device(&dev(id)).unwrap();
        }
        s.save_route(&SavedRoute {
            app_id: "spotify".into(),
            app_name: "Spotify".into(),
            device_ids: vec!["old.routed".into(), "fresh".into()],
            volume: None,
        })
        .unwrap();
        s.set_fallback_device(Some(&"old.fallback".into())).unwrap();
        s.conn()
            .execute("UPDATE devices SET last_seen = 0 WHERE id LIKE 'old.%' OR id LIKE 'boombox.%'", [])
            .unwrap();

        assert_eq!(s.prune_devices(1000).unwrap(), 2);
        let left: Vec<String> = s.known_devices().unwrap().into_iter().map(|d| d.id.0).collect();
        assert!(left.contains(&"old.routed".to_string()), "still in a saved route: {left:?}");
        assert!(left.contains(&"old.fallback".to_string()), "still the fallback: {left:?}");
        assert!(left.contains(&"fresh".to_string()), "seen recently: {left:?}");
        assert!(!left.iter().any(|d| d.starts_with("boombox.") || d == "old.unused"), "{left:?}");
    }

    #[test]
    fn reopen_keeps_data() {
        let dir = std::env::temp_dir().join(format!("boombox-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        let _ = std::fs::remove_file(&path);
        {
            let s = Store::open(&path).unwrap();
            s.remember_device(&KnownDevice {
                id: "bluez_output.jbl".into(),
                name: "JBL".into(),
                kind: DeviceKind::Bluetooth,
            })
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.known_devices().unwrap()[0].kind, DeviceKind::Bluetooth);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
