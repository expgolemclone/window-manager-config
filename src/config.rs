use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

pub const LOCAL_GLASS: &str = "glass.local.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    pub auto_hide: bool,
    pub dark_mode: bool,
    pub transparency: bool,
    pub center_taskbar: bool,
    pub desktop_icons: bool,
    pub cursor_scheme: String,
    pub wallpaper: PathBuf,
    pub windhawk_hosts: Vec<PathBuf>,
    pub windhawk_mods: BTreeMap<String, String>,
}

impl Appearance {
    pub fn read(root: &Path) -> Result<Self> {
        let path = root.join("appearance.json");
        serde_json::from_slice(
            &fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
        )
        .with_context(|| format!("invalid appearance: {}", path.display()))
    }
}

pub fn data_directory() -> Result<PathBuf> {
    let root = PathBuf::from(env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is missing")?);
    ensure!(root.is_absolute(), "LOCALAPPDATA must be absolute");
    Ok(root.join("komorebi"))
}

pub fn system_tool(relative: &str) -> Result<PathBuf> {
    let root = PathBuf::from(env::var_os("SystemRoot").context("SystemRoot is missing")?);
    ensure!(root.is_absolute(), "SystemRoot must be absolute");
    let path = root.join(relative);
    ensure!(
        path.is_file(),
        "Windows tool is missing: {}",
        path.display()
    );
    Ok(path)
}

pub fn directory(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && path.is_dir(),
        "configuration must be an existing absolute directory"
    );
    for name in ["komorebi.json", "whkdrc"] {
        ensure!(
            path.join(name).is_file(),
            "configuration file is missing: {name}"
        );
    }
    path.canonicalize()
        .context("resolving configuration directory")
}

pub fn read(root: &Path) -> Result<Value> {
    let object = |path: &Path| -> Result<Map<String, Value>> {
        serde_json::from_slice(
            &fs::read(path).with_context(|| format!("reading {}", path.display()))?,
        )
        .with_context(|| format!("invalid configuration: {}", path.display()))
    };
    let mut config = object(&root.join("komorebi.json"))?;
    let local = root.join(LOCAL_GLASS);
    if local.try_exists()? {
        config.extend(object(&local)?);
    }
    Ok(Value::Object(config))
}

pub fn schema_version(config: &Value) -> Result<&str> {
    let schema = config["$schema"]
        .as_str()
        .context("komorebi.json has no schema URL")?;
    let version = schema
        .strip_prefix("https://raw.githubusercontent.com/LGUG2Z/komorebi/v")
        .and_then(|value| value.strip_suffix("/schema.json"))
        .context("unexpected komorebi schema URL")?;
    ensure!(
        !version.is_empty()
            && version.split('.').count() == 3
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())),
        "invalid schema version"
    );
    Ok(version)
}
