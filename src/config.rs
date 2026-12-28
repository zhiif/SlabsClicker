use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SingleConfig {
    pub button: String,      // "left" | "right" | "middle"
    pub click_type: String,  // "single" | "double"
    pub interval_ms: u64,
    pub jitter_ms: u64,
    pub repeat_mode: String, // "infinite" | "count"
    pub repeat_count: u32,
    pub pos_mode: String,    // "current" | "fixed"
    pub x: i32,
    pub y: i32,
}

impl Default for SingleConfig {
    fn default() -> Self {
        Self {
            button: "left".to_string(),
            click_type: "single".to_string(),
            interval_ms: 100,
            jitter_ms: 0,
            repeat_mode: "infinite".to_string(),
            repeat_count: 100,
            pos_mode: "current".to_string(),
            x: 500,
            y: 400,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickPoint {
    pub id: u32,
    pub name: String,
    pub enabled: bool,
    pub x: i32,
    pub y: i32,
    pub button: String,     // "left" | "right" | "middle"
    pub click_type: String, // "single" | "double"
    pub delay_ms: u64,
}

impl Default for ClickPoint {
    fn default() -> Self {
        Self {
            id: 1,
            name: "Titik 1".to_string(),
            enabled: true,
            x: 400,
            y: 350,
            button: "left".to_string(),
            click_type: "single".to_string(),
            delay_ms: 150,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiConfig {
    pub loop_mode: String, // "infinite" | "count"
    pub loop_count: u32,
    pub jitter_ms: u64,
    pub show_markers: bool,
    pub points: Vec<ClickPoint>,
}

impl Default for MultiConfig {
    fn default() -> Self {
        Self {
            loop_mode: "infinite".to_string(),
            loop_count: 10,
            jitter_ms: 0,
            show_markers: false,
            points: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: String,        // "dark" | "light"
    pub lang: String,         // "id" | "en"
    pub mode: String,         // "single" | "multi"
    pub hotkey_vk: u32,       // default 0x75 (F6)
    pub hotkey_label: String, // "F6"
    pub trigger_mode: String, // "toggle" | "hold"
    pub autostart: bool,
    pub run_as_admin: bool,
    pub single: SingleConfig,
    pub multi: MultiConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            lang: "id".to_string(),
            mode: "single".to_string(),
            hotkey_vk: 0x75,
            hotkey_label: "F6".to_string(),
            trigger_mode: "toggle".to_string(),
            autostart: false,
            run_as_admin: false,
            single: SingleConfig::default(),
            multi: MultiConfig::default(),
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("data").join("config.json")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    let def = AppConfig::default();
    save_config(&def);
    def
}

pub fn save_config(cfg: &AppConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, json);
    }
}
