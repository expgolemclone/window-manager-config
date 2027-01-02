use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, process::Command};

const CLIP: &str = include_str!("corners/clip.h");
const CONTOUR: &str = include_str!("corners/contour.h");

// Only build the reviewed Windhawk sources. Never compile a changed mod as administrator.
fn source_hash(id: &str) -> Option<&'static str> {
    Some(match id {
        "windows-11-file-explorer-styler" => {
            "0ebcaded0bcc97b13aaad4be192a5890baab8887aa3c9fc11b903ac47276aa00"
        }
        "windows-11-notification-center-styler" => {
            "bde7d763e1d2e2f0be98c6ca6d85d65796975d6005405c5bdb388f565075d1ac"
        }
        "windows-11-start-menu-styler" => {
            "23cc778d1a99802f0d1a1838176704a2ef9fd4dfbe9821e74ab25f8fa86eb0d5"
        }
        "windows-11-taskbar-styler" => {
            "91ff9039dfb79dd0c838ddab448329c7c5a8fea48919f3e6363387d3e2380e23"
        }
        "explorer-translucent-menus" => {
            "c43e5838aaae63334fd529154a2eb88dd34e3ab9cec14a206e22ac18d9d6a797"
        }
        _ => return None,
    })
}

fn patch(id: &str, mut source: String) -> Result<String> {
    let mut replace = |anchor: &str, body: &str| -> Result<()> {
        ensure!(
            source.matches(anchor).count() == 1,
            "unexpected {id} source: {anchor}"
        );
        source = source.replace(anchor, body);
        Ok(())
    };
    if id == "explorer-translucent-menus" {
        replace(
            "radius + 0.5f - std::sqrt(dx * dx + dy * dy)",
            "radius + 0.5f - std::cbrt(std::abs(dx*dx*dx) + std::abs(dy*dy*dy))",
        )?;
    } else {
        let target = match id {
            "windows-11-file-explorer-styler" => "#define CORNERS_WINUI3",
            "windows-11-start-menu-styler" => "#define CORNERS_LAUNCHER",
            "windows-11-taskbar-styler" => "#define CORNERS_TASKBAR",
            _ => "",
        };
        replace(
            "struct ElementCustomizationState {",
            &format!(
                "{target}\n#include \"clip.h\"\nstruct ElementCustomizationState {{\n    std::shared_ptr<corners::Clip> corners;"
            ),
        )?;
        replace(
            "    elementCustomizationState.perVisualStateGroup.clear();",
            "    elementCustomizationState.perVisualStateGroup.clear();
    elementCustomizationState.corners.reset();
    elementCustomizationState.corners = corners::apply(element, resolved.overridesPerVSG);",
        )?;
    }
    Ok(source)
}

pub fn library(id: &str, version: &str, current: &str, stock: bool) -> Result<Option<String>> {
    let Some(expected) = source_hash(id) else {
        return Ok(None);
    };
    let data = PathBuf::from(env::var("ProgramData")?).join("Windhawk");
    let mods = data.join("Engine/Mods/64");
    let stem = current
        .strip_suffix(".dll")
        .context("expected a Windhawk DLL")?;
    let stem = stem.split_once("-l3-").map_or(stem, |(base, _)| base);
    ensure!(
        stem.strip_prefix(&format!("{id}_{version}_"))
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())),
        "unexpected library for {id}"
    );
    let original = format!("{stem}.dll");
    ensure!(
        mods.join(&original).is_file(),
        "missing original {original}"
    );
    if stock {
        return Ok(Some(original));
    }
    let source = fs::read_to_string(data.join(format!("ModsSource/{id}.wh.cpp")))?;
    ensure!(
        hex::encode(Sha256::digest(&source)) == expected,
        "unreviewed source for {id}"
    );
    let source = patch(id, source)?;
    let mut hash = Sha256::new().chain_update(&source);
    if id != "explorer-translucent-menus" {
        hash.update(CLIP);
        hash.update(CONTOUR);
    }
    let hash = hash.finalize();
    let name = format!("{stem}-l3-{}.dll", hex::encode(&hash[..8]));
    if mods.join(&name).is_file() {
        return Ok(Some(name));
    }

    let root = windhawk()?;
    let build = tempfile::tempdir_in(PathBuf::from(env::var("DEV_ROOT")?).join("tmp"))?;
    let dir = build.path();
    fs::write(dir.join("clip.h"), CLIP)?;
    fs::write(dir.join("contour.h"), CONTOUR)?;
    fs::write(dir.join("mod.cpp"), &source)?;
    let libs = source
        .lines()
        .find_map(|line| line.strip_prefix("// @compilerOptions"))
        .context("Windhawk linker options missing")?;
    eprintln!("Building {name}");
    let status = Command::new(root.join("Compiler/bin/clang++.exe"))
        .current_dir(dir)
        .args([
            "-std=c++23",
            "-O2",
            "-shared",
            "-DUNICODE",
            "-D_UNICODE",
            "-DWINVER=0x0A00",
            "-D_WIN32_WINNT=0x0A00",
            "-D_WIN32_IE=0x0A00",
            "-DNTDDI_VERSION=0x0A000008",
            "-D__USE_MINGW_ANSI_STDIO=0",
            "-DWH_MOD",
        ])
        .arg(format!("-DWH_MOD_ID=L\"{id}\""))
        .arg(format!("-DWH_MOD_VERSION=L\"{version}\""))
        .arg(root.join("Engine/1.7.3/64/windhawk.lib"))
        .args([
            "-include",
            "windhawk_api.h",
            "-target",
            "x86_64-w64-mingw32",
            "-Wl,--export-all-symbols",
            "mod.cpp",
            "-o",
            "mod.dll",
            "-ld2d1",
        ])
        .args(libs.split_ascii_whitespace())
        .status()?;
    ensure!(status.success(), "compiling {id} failed");
    // Publish only complete builds, with the DLL directory's access permissions.
    let mut artifact = tempfile::NamedTempFile::new_in(&mods)?;
    std::io::copy(&mut fs::File::open(dir.join("mod.dll"))?, &mut artifact)?;
    artifact.persist_noclobber(mods.join(&name))?;
    Ok(Some(name))
}

fn windhawk() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var("ProgramFiles")?).join("Windhawk"))
}

#[cfg(all(test, feature = "live-tests"))]
#[test]
fn continuous_geometry() -> Result<()> {
    let mut compiler = Command::new(windhawk()?.join("Compiler/bin/clang++.exe"));
    compiler.args(["-std=c++23", "-fsyntax-only", "tests/native/corners.cpp"]);
    window_manager_config::process::capture(compiler, std::time::Duration::from_secs(30))?;
    Ok(())
}
