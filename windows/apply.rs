mod corners;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use window_manager_config::{
    config::{self, Appearance},
    windows::{display, privilege},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{
                DWPOS_SPAN, DesktopWallpaper, IDesktopWallpaper, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
                SHChangeNotify, SHELLSTATEA, SHGetSetSettings, SSF_HIDEICONS,
            },
            WindowsAndMessaging::{SPI_SETCURSORS, SPIF_SENDCHANGE, SystemParametersInfoW},
        },
    },
    core::{HSTRING, PCWSTR},
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE, Transaction, Value};

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Setting {
    Text(String),
    Number(u32),
    Background { background_image: PathBuf },
}

#[derive(Parser)]
struct Options {
    /// Apply only the shell styles, without changing desktop personalization or Start pins.
    #[arg(long)]
    windhawk_only: bool,
    /// Select the original installed renderers instead of the local continuous-corner builds.
    #[arg(long)]
    stock_corners: bool,
}

fn windhawk(root: &Path, profile: &Appearance, tx: &Transaction, stock: bool) -> Result<()> {
    let engine = LOCAL_MACHINE.open(r"SOFTWARE\Windhawk\Engine")?;
    let mods = engine.open("Mods")?;
    let dir = root.join("windhawk");
    let hosts = profile
        .windhawk_hosts
        .iter()
        .map(|file| {
            let path = config::system_tool(file.to_str().context("invalid host path")?)?;
            Ok(path.to_string_lossy().into_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(!hosts.is_empty(), "no Windhawk hosts");
    // The host policy is global. Never silently disable an unrelated installed mod.
    for id in mods.keys()? {
        ensure!(
            profile.windhawk_mods.contains_key(&id),
            "unmanaged Windhawk mod: {id}"
        );
    }
    let scope = engine.options().write().transaction(tx).open("Settings")?;
    scope.set_string("Exclude", "*")?;
    scope.set_string("Include", hosts.join("|"))?;

    for (id, version) in &profile.windhawk_mods {
        let path = dir.join(format!("{id}.json"));
        let settings: BTreeMap<String, Setting> = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("invalid settings for {id}"))?;
        ensure!(!settings.is_empty(), "empty settings for {id}");
        let key = mods
            .options()
            .read()
            .write()
            .transaction(tx)
            .open(id)
            .with_context(|| format!("install {id} in Windhawk first"))?;
        ensure!(
            key.get_string("Version")? == *version,
            "expected {id} {version}"
        );
        let current_library = key.get_string("LibraryFileName")?;
        ensure!(!current_library.is_empty(), "missing library for {id}");
        if let Some(library) = corners::library(id, version, &current_library, stock)?
            && library != current_library
        {
            key.set_string("LibraryFileName", library)?;
        }
        let target = key
            .options()
            .create()
            .read()
            .write()
            .transaction(tx)
            .open("Settings")?;
        let mut desired = BTreeMap::new();
        for (name, setting) in settings {
            let value = match setting {
                Setting::Text(s) => Value::from(s.as_str()),
                Setting::Number(n) => Value::from(n),
                Setting::Background { background_image } => {
                    let image = root.join(background_image);
                    ensure!(image.is_file(), "missing background: {}", image.display());
                    let path = image
                        .to_str()
                        .context("invalid image path")?
                        .replace('&', "&amp;");
                    let style = format!(
                        r#"Background:=<ImageBrush Stretch="Uniform" ImageSource="{path}"/>"#
                    );
                    Value::from(style.as_str())
                }
            };
            desired.insert(name, value);
        }
        let current: BTreeMap<_, _> = target.values()?.collect();
        if current != desired {
            for name in current.keys().filter(|name| !desired.contains_key(*name)) {
                target.remove_value(name)?;
            }
            for (name, value) in desired {
                target.set_value(name, &value)?;
            }
            key.set_u32(
                "SettingsChangeTime",
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as u32,
            )?;
        }
        if key.get_u32("Disabled")? != 0 {
            key.set_u32("Disabled", 0)?;
        }
    }
    Ok(())
}

fn start_pins(root: &Path, tx: &Transaction) -> Result<()> {
    let file = root.join("start-pins.json");
    let layout: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    ensure!(
        layout["applyOnce"] == true
            && layout["pinnedList"]
                .as_array()
                .is_some_and(|pins| !pins.is_empty()),
        "expected a nonempty, one-time Start layout"
    );

    let policy = CURRENT_USER
        .options()
        .create()
        .read()
        .write()
        .transaction(tx)
        .open(r"Software\Policies\Microsoft\Windows\Explorer")?;
    let path = file.to_str().context("invalid Start layout path")?;
    if policy.values()?.any(|(name, _)| {
        name.eq_ignore_ascii_case("ConfigureStartPins")
            || name.eq_ignore_ascii_case("ConfigureStartPinsJSON")
    }) {
        ensure!(
            policy.get_string("ConfigureStartPinsJSON")? == path
                && policy.get_u32("ConfigureStartPins")? == 1,
            "refusing to replace an existing Start pins policy"
        );
        return Ok(());
    }
    policy.set_expand_string("ConfigureStartPinsJSON", path)?;
    policy.set_u32("ConfigureStartPins", 1)?;
    Ok(())
}

fn recycle_bin_icons(root: &Path, tx: &Transaction) -> Result<()> {
    let icons = CURRENT_USER
        .options()
        .create()
        .write()
        .transaction(tx)
        .open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon")?;
    for state in ["empty", "full"] {
        let path = root.join("icons").join(format!("recycle-bin-{state}.ico"));
        ensure!(path.is_file(), "missing icon: {}", path.display());
        // Explorer needs the index even for standalone icons to refresh on state changes.
        let location = format!("{},0", path.to_str().context("invalid icon path")?);
        icons.set_expand_string(state, &location)?;
        if state == "empty" {
            icons.set_expand_string("", &location)?;
        }
    }
    Ok(())
}

fn cursors(scheme: &str, tx: &Transaction) -> Result<()> {
    const ROLES: [&str; 17] = [
        "Arrow",
        "Help",
        "AppStarting",
        "Wait",
        "Crosshair",
        "IBeam",
        "NWPen",
        "No",
        "SizeNS",
        "SizeWE",
        "SizeNWSE",
        "SizeNESW",
        "SizeAll",
        "UpArrow",
        "Hand",
        "Pin",
        "Person",
    ];
    let schemes = LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cursors\Schemes")?;
    let files = schemes.get_string(scheme)?;
    let system = env::var("SystemRoot")?;
    let key = CURRENT_USER
        .options()
        .write()
        .transaction(tx)
        .open(r"Control Panel\Cursors")?;
    let mut paths = files.split(',');
    for role in ROLES {
        let path = paths
            .next()
            .context("incomplete cursor scheme")?
            .replace("%SystemRoot%", &system);
        ensure!(
            path.is_empty() || Path::new(&path).is_file(),
            "missing cursor: {path}"
        );
        key.set_string(role, path)?;
    }
    key.set_string("", scheme)?;
    key.set_u32("Scheme Source", 2)?;
    Ok(())
}

fn apply(root: &Path, options: Options) -> Result<()> {
    let profile = Appearance::read(root)?;
    let tx = Transaction::new()?;
    windhawk(root, &profile, &tx, options.stock_corners)?;
    if options.windhawk_only {
        tx.commit()?;
        return Ok(());
    }
    let local = root.join(config::LOCAL_GLASS);
    let glass = root.join("glass.json");
    let _: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&fs::read(&glass)?)?;
    let linked = local.try_exists()?;
    if linked {
        ensure!(
            local.canonicalize()? == glass.canonicalize()?,
            "refusing to replace {}",
            local.display()
        );
    }
    let image = root.join(&profile.wallpaper);
    ensure!(image.is_file(), "missing wallpaper: {}", image.display());
    let desktop: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)? };
    start_pins(root, &tx)?;
    if profile.desktop_icons {
        recycle_bin_icons(root, &tx)?;
    }
    cursors(&profile.cursor_scheme, &tx)?;
    let explorer = CURRENT_USER
        .options()
        .write()
        .transaction(&tx)
        .open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced")?;
    explorer.set_u32("TaskbarAl", profile.center_taskbar.into())?;
    explorer.set_u32("ShowClockInNotificationCenter", 1)?;
    let colors = CURRENT_USER
        .options()
        .write()
        .transaction(&tx)
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")?;
    colors.set_u32("EnableTransparency", profile.transparency.into())?;
    for slot in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        colors.set_u32(slot, (!profile.dark_mode).into())?;
    }
    tx.commit()?;

    // SSF_HIDEICONS selects SHELLSTATE.fHideIcons, bit 12 of the first packed DWORD.
    let mut icons = SHELLSTATEA {
        _bitfield1: i32::from(!profile.desktop_icons) << 12,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(SPI_SETCURSORS, 0, None, SPIF_SENDCHANGE)?;
        SHGetSetSettings(Some(&mut icons), SSF_HIDEICONS, true);
        if profile.desktop_icons {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        desktop.SetPosition(DWPOS_SPAN)?;
        desktop.SetWallpaper(PCWSTR::null(), &HSTRING::from(image.as_os_str()))?;
    }
    display::set_taskbar_auto_hide(profile.auto_hide)?;
    if !linked {
        std::os::windows::fs::symlink_file("glass.json", local)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let options = Options::parse();
    ensure!(privilege::is_elevated()?, "run as administrator");
    let root = env::current_dir()?.join("windows");
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = apply(&root, options);
    unsafe { CoUninitialize() };
    result
}
