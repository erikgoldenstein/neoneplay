use neoneplay_auth::{AuthProfile, SecretBundle, ServerConfig};
use neoneplay_core::CanvasDocument;
use neoneplay_ontology::{CustomOntologySource, OntologyVersion};
use serde::{Deserialize, Serialize};
#[cfg(not(target_family = "wasm"))]
use std::collections::HashMap;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Storage unavailable: {0}")]
    Unavailable(String),
}

/// Default duration (in seconds) before notifications auto-dismiss when not hovered.
pub const DEFAULT_NOTIFICATION_TIMEOUT_SECS: u64 = 5;

/// Default traversal depth (hops) when full-text search inspects linked Logistics Objects.
pub const DEFAULT_SEARCH_LINKED_DEPTH: u32 = 3;

/// Interface color theme mode (defaults to following the OS / browser preference).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Behavior when left-dragging on empty canvas space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasDragMode {
    /// Normal left-drag pans the canvas; Shift+left-drag selects multiple cards (default).
    #[default]
    PanDefaultShiftSelect,
    /// Normal left-drag selects multiple cards; middle/right-drag or Alt/Ctrl+drag pans.
    SelectDefault,
}

/// Complete persisted application configuration (survives restarts on native & web).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Interface theme preference: `system` (default), `light`, or `dark`.
    #[serde(default)]
    pub theme_mode: ThemeMode,
    /// Behavior when left-dragging on empty canvas space (defaults to pan + Shift-drag multi-select).
    #[serde(default)]
    pub canvas_drag_mode: CanvasDragMode,
    /// Legacy boolean kept in sync for backward compatibility with older configs.
    #[serde(default)]
    pub dark_mode: bool,
    /// Duration in seconds before notifications auto-dismiss when not hovered.
    #[serde(default = "default_notification_timeout_secs")]
    pub notification_timeout_secs: u64,
    /// Whether top-bar full-text search also crawls linked Logistics Objects beyond loaded cards.
    #[serde(default)]
    pub search_linked_objects: bool,
    /// Maximum hop depth when searching linked Logistics Objects (defaults to 3).
    #[serde(default = "default_search_linked_depth")]
    pub search_linked_depth: u32,
    /// Proxy base URL used by default for servers with `use_proxy = true`.
    #[serde(default = "default_proxy_url")]
    pub proxy_url: Option<String>,
    /// Selected built-in ONE Record ontology releases (defaults to 2026-07; multiple allowed).
    #[serde(default = "default_ontology_versions")]
    pub enabled_ontology_versions: Vec<OntologyVersion>,
    /// User-added custom extension ontologies (`.ttl` files/URLs merged on top of ONE Record).
    #[serde(default)]
    pub custom_ontologies: Vec<CustomOntologySource>,
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
    #[serde(default)]
    pub auth_profiles: Vec<AuthProfile>,
    #[serde(default)]
    pub last_canvas: Option<CanvasDocument>,
}

fn default_notification_timeout_secs() -> u64 {
    DEFAULT_NOTIFICATION_TIMEOUT_SECS
}

fn default_search_linked_depth() -> u32 {
    DEFAULT_SEARCH_LINKED_DEPTH
}

fn default_ontology_versions() -> Vec<OntologyVersion> {
    vec![OntologyVersion::V2026_07]
}

fn default_proxy_url() -> Option<String> {
    #[cfg(target_family = "wasm")]
    {
        web_sys::window()
            .and_then(|w| w.location().origin().ok())
            .or_else(|| Some("http://127.0.0.1:8088".to_string()))
    }
    #[cfg(not(target_family = "wasm"))]
    {
        Some("http://127.0.0.1:8088".to_string())
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            canvas_drag_mode: CanvasDragMode::PanDefaultShiftSelect,
            dark_mode: false,
            notification_timeout_secs: DEFAULT_NOTIFICATION_TIMEOUT_SECS,
            search_linked_objects: false,
            search_linked_depth: DEFAULT_SEARCH_LINKED_DEPTH,
            proxy_url: default_proxy_url(),
            enabled_ontology_versions: default_ontology_versions(),
            custom_ontologies: Vec::new(),
            servers: Vec::new(),
            auth_profiles: Vec::new(),
            last_canvas: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod platform {
    use super::*;
    use directories::ProjectDirs;
    use std::fs;
    use std::path::PathBuf;

    const KEYRING_SERVICE: &str = "neoneplay";

    fn config_dir() -> Result<PathBuf, StorageError> {
        let dirs = ProjectDirs::from("org", "neoneplay", "neoneplay")
            .ok_or_else(|| StorageError::Unavailable("Cannot resolve OS config dir".into()))?;
        let path = dirs.config_dir().to_path_buf();
        fs::create_dir_all(&path)?;
        Ok(path)
    }

    pub fn load_config() -> Result<AppConfig, StorageError> {
        let path = config_dir()?.join("config.json");
        if !path.exists() {
            return Ok(AppConfig::default());
        }
        let content = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&content)?)
    }

    pub fn save_config(cfg: &AppConfig) -> Result<(), StorageError> {
        let path = config_dir()?.join("config.json");
        let content = serde_json::to_string_pretty(cfg)?;
        fs::write(path, content)?;
        Ok(())
    }

    fn fallback_secrets_path() -> Result<PathBuf, StorageError> {
        Ok(config_dir()?.join("secrets.json"))
    }

    pub fn load_secret(owner_id: Uuid) -> SecretBundle {
        let key = owner_id.to_string();
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &key) {
            if let Ok(raw) = entry.get_password() {
                if let Ok(bundle) = serde_json::from_str::<SecretBundle>(&raw) {
                    return bundle;
                }
            }
        }
        // Fallback file for headless Linux environments without a Secret Service daemon
        if let Ok(path) = fallback_secrets_path() {
            if let Ok(raw) = fs::read_to_string(path) {
                if let Ok(map) = serde_json::from_str::<HashMap<String, SecretBundle>>(&raw) {
                    if let Some(bundle) = map.get(&key) {
                        return bundle.clone();
                    }
                }
            }
        }
        SecretBundle::default()
    }

    pub fn save_secret(owner_id: Uuid, bundle: &SecretBundle) -> Result<(), StorageError> {
        let key = owner_id.to_string();
        let raw = serde_json::to_string(bundle)?;
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &key) {
            if entry.set_password(&raw).is_ok() {
                return Ok(());
            }
        }
        // Fallback to restricted local file
        let path = fallback_secrets_path()?;
        let mut map: HashMap<String, SecretBundle> = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        map.insert(key, bundle.clone());
        fs::write(&path, serde_json::to_string_pretty(&map)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn delete_secret(owner_id: Uuid) {
        let key = owner_id.to_string();
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &key) {
            let _ = entry.delete_credential();
        }
        if let Ok(path) = fallback_secrets_path() {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(mut map) = serde_json::from_str::<HashMap<String, SecretBundle>>(&raw) {
                    map.remove(&key);
                    let _ = fs::write(&path, serde_json::to_string_pretty(&map).unwrap_or_default());
                }
            }
        }
    }
}

#[cfg(target_family = "wasm")]
mod platform {
    use super::*;

    const CONFIG_KEY: &str = "neoneplay_config_v2";
    const SECRET_PREFIX: &str = "neoneplay_secret_v2_";

    fn local_storage() -> Result<web_sys::Storage, StorageError> {
        web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| StorageError::Unavailable("localStorage unavailable".into()))
    }

    pub fn load_config() -> Result<AppConfig, StorageError> {
        let storage = local_storage()?;
        match storage.get_item(CONFIG_KEY).ok().flatten() {
            Some(raw) => Ok(serde_json::from_str(&raw)?),
            None => Ok(AppConfig::default()),
        }
    }

    pub fn save_config(cfg: &AppConfig) -> Result<(), StorageError> {
        let storage = local_storage()?;
        let raw = serde_json::to_string(cfg)?;
        storage
            .set_item(CONFIG_KEY, &raw)
            .map_err(|_| StorageError::Unavailable("Failed writing localStorage".into()))?;
        Ok(())
    }

    pub fn load_secret(owner_id: Uuid) -> SecretBundle {
        let Ok(storage) = local_storage() else {
            return SecretBundle::default();
        };
        let key = format!("{SECRET_PREFIX}{owner_id}");
        storage
            .get_item(&key)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_secret(owner_id: Uuid, bundle: &SecretBundle) -> Result<(), StorageError> {
        let storage = local_storage()?;
        let key = format!("{SECRET_PREFIX}{owner_id}");
        let raw = serde_json::to_string(bundle)?;
        storage
            .set_item(&key, &raw)
            .map_err(|_| StorageError::Unavailable("Failed writing secret".into()))?;
        Ok(())
    }

    pub fn delete_secret(owner_id: Uuid) {
        if let Ok(storage) = local_storage() {
            let _ = storage.remove_item(&format!("{SECRET_PREFIX}{owner_id}"));
        }
    }
}

pub use platform::{delete_secret, load_config, load_secret, save_config, save_secret};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_config_roundtrips_json() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.theme_mode, ThemeMode::System);
        assert_eq!(cfg.canvas_drag_mode, CanvasDragMode::PanDefaultShiftSelect);
        assert_eq!(cfg.notification_timeout_secs, 5);
        assert!(!cfg.search_linked_objects);
        assert_eq!(cfg.search_linked_depth, 3);
        cfg.theme_mode = ThemeMode::Dark;
        cfg.canvas_drag_mode = CanvasDragMode::SelectDefault;
        cfg.dark_mode = true;
        cfg.notification_timeout_secs = 25;
        cfg.search_linked_objects = true;
        cfg.search_linked_depth = 5;
        cfg.servers.push(ServerConfig::new(
            "Airline XYZ",
            "https://neone.airline.example",
            "#DD7373",
        ));
        let json = serde_json::to_string(&cfg).unwrap();
        let decoded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.theme_mode, ThemeMode::Dark);
        assert_eq!(decoded.canvas_drag_mode, CanvasDragMode::SelectDefault);
        assert!(decoded.dark_mode);
        assert_eq!(decoded.notification_timeout_secs, 25);
        assert!(decoded.search_linked_objects);
        assert_eq!(decoded.search_linked_depth, 5);
        assert_eq!(decoded.servers.len(), 1);
        assert!(decoded.servers[0].use_proxy);

        // Legacy configs without new fields fall back to defaults
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.theme_mode, ThemeMode::System);
        assert_eq!(
            legacy.canvas_drag_mode,
            CanvasDragMode::PanDefaultShiftSelect
        );
        assert_eq!(legacy.notification_timeout_secs, 5);
        assert!(!legacy.search_linked_objects);
        assert_eq!(legacy.search_linked_depth, 3);
    }
}
