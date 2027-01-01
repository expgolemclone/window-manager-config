use crate::{
    config,
    log::Log,
    model::{self, Screen, Stability},
    process::{self, Job},
    windows::{
        display::{self, Adapter},
        poll, processes,
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW},
    core::w,
};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(120);
pub const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);

pub trait Backend {
    type Prepared;
    type Attempt;
    fn prepare(&self, recover: bool) -> Result<Self::Prepared>;
    fn stop(&self, prepared: &Self::Prepared) -> Result<()>;
    fn recover(&self, prepared: &Self::Prepared) -> Result<()>;
    fn start(&self, prepared: &Self::Prepared) -> Result<Self::Attempt>;
    fn verify(&self, prepared: &Self::Prepared) -> Result<()>;
    fn release(&self, attempt: Self::Attempt);
    fn abort(&self, attempt: Self::Attempt) -> Result<()>;
}

pub fn run(backend: &impl Backend, recover: bool) -> Result<()> {
    let prepared = backend.prepare(recover)?;
    backend.stop(&prepared)?;
    if recover {
        backend.recover(&prepared)?;
    }
    let attempt = backend.start(&prepared)?;
    match backend.verify(&prepared) {
        Ok(()) => {
            backend.release(attempt);
            Ok(())
        }
        Err(error) => {
            if let Err(cleanup) = backend.abort(attempt) {
                bail!("{error:#}; startup cleanup failed: {cleanup:#}");
            }
            Err(error)
        }
    }
}

pub struct Native<'a> {
    pub root: PathBuf,
    pub log: &'a Log,
}

pub struct Prepared {
    komorebic: PathBuf,
    path: OsString,
    screens: Vec<Screen>,
    startup: StagedConfig,
    bars: Vec<StagedConfig>,
    programs: [PathBuf; 3],
    adapter: Option<Adapter>,
    pnputil: Option<PathBuf>,
}

struct StagedConfig {
    temp: tempfile::TempPath,
    path: PathBuf,
}

impl StagedConfig {
    fn write(path: PathBuf, config: &serde_json::Value) -> Result<Self> {
        let mut file = tempfile::Builder::new()
            .suffix(".json")
            .tempfile_in(path.parent().context("missing configuration directory")?)?;
        serde_json::to_writer(&mut file, config)?;
        Ok(Self {
            temp: file.into_temp_path(),
            path,
        })
    }

    fn publish(&self) -> Result<()> {
        std::fs::rename(&self.temp, &self.path)
            .with_context(|| format!("publishing {}", self.path.display()))
    }
}

fn installed(name: &str) -> Result<PathBuf> {
    which::which(name)
        .with_context(|| format!("{name} is not installed or not on PATH"))?
        .canonicalize()
        .with_context(|| format!("resolving {name}"))
}

fn processes_ready(count: usize, expected: usize) -> Result<bool> {
    ensure!(
        count <= expected,
        "too many managed processes during readiness: {count}, expected {expected}"
    );
    Ok(count == expected)
}

impl Native<'_> {
    fn invocation(&self, prepared: &Prepared, program: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .args(arguments)
            .env("PATH", &prepared.path)
            .env("KOMOREBI_CONFIG_HOME", &self.root)
            .env("WHKD_CONFIG_HOME", &self.root);
        command
    }

    fn command(
        &self,
        prepared: &Prepared,
        arguments: &[&str],
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        self.log
            .event(format!("komorebic: {}", arguments.join(" ")))?;
        process::capture(
            self.invocation(prepared, &prepared.komorebic, arguments),
            timeout,
        )
    }
}

impl Backend for Native<'_> {
    type Prepared = Prepared;
    type Attempt = Job;

    fn prepare(&self, recover: bool) -> Result<Prepared> {
        self.log.event("preflight")?;
        let executable = env::current_exe().context("resolving the running native helper")?;
        let mut configuration = config::read(&self.root)?;
        let appearance = config::apply_appearance(&self.root, &mut configuration)?;
        let version = config::schema_version(&configuration)?.to_owned();
        let komorebic = installed("komorebic.exe")?;
        let komorebi = installed("komorebi.exe")?;
        let whkd = installed("whkd.exe")?;
        ensure!(
            komorebic.parent() == komorebi.parent(),
            "komorebic and komorebi resolve to different installations"
        );
        let mut directories: Vec<_> = [&komorebic, &whkd, &executable]
            .into_iter()
            .map(|path| {
                path.parent()
                    .context("executable has no directory")
                    .map(PathBuf::from)
            })
            .collect::<Result<_>>()?;
        let inherited = env::var_os("PATH").context("PATH is missing")?;
        for directory in env::split_paths(&inherited) {
            if !directories.iter().any(|path| {
                path.to_string_lossy()
                    .eq_ignore_ascii_case(&directory.to_string_lossy())
            }) {
                directories.push(directory);
            }
        }
        let path = env::join_paths(directories)?;
        let screens = display::screens()?;
        let (adapter, pnputil) = if recover {
            let adapters = display::healthy_adapters()?;
            ensure!(
                adapters.len() == 1,
                "expected exactly one healthy display adapter, found {}",
                adapters.len()
            );
            (
                adapters.into_iter().next(),
                Some(config::system_tool("System32/pnputil.exe")?),
            )
        } else {
            (None, None)
        };
        let bar = komorebi
            .parent()
            .context("komorebi directory is missing")?
            .join("komorebi-bar.exe");
        let data = config::data_directory()?;
        model::configure_monitors(&mut configuration, &screens)?;
        let mut bars = Vec::new();
        if let Some(mut template) = appearance {
            // The upstream --bar launcher embeds paths in single-quoted PowerShell strings.
            ensure!(
                !data.to_string_lossy().contains('\''),
                "unsupported quote in bar path"
            );
            for index in 0..screens.len() {
                template["monitor"] = index.into();
                let path = data.join(format!("window-manager-bar-{index}.json"));
                bars.push(StagedConfig::write(path, &template)?);
            }
            configuration["bar_configurations"] =
                serde_json::to_value(bars.iter().map(|bar| &bar.path).collect::<Vec<_>>())?;
        }
        let startup = StagedConfig::write(
            data.join("window-manager-config.generated.json"),
            &configuration,
        )?;
        let prepared = Prepared {
            komorebic,
            path,
            screens,
            startup,
            bars,
            programs: [komorebi, whkd, bar],
            adapter,
            pnputil,
        };
        let actual = process::capture(
            self.invocation(&prepared, &prepared.komorebic, &["--version"]),
            COMMAND_TIMEOUT,
        )?;
        let actual = std::str::from_utf8(&actual)?;
        ensure!(
            actual.lines().next() == Some(format!("komorebic {version}").as_str()),
            "installed komorebic version does not match configured schema {version}"
        );
        self.log
            .event("validating configuration with installed komorebic")?;
        let mut check = self.invocation(
            &prepared,
            &prepared.komorebic,
            &["check", "--komorebi-config"],
        );
        check.arg(&prepared.startup.temp);
        process::capture(check, COMMAND_TIMEOUT)
            .context("installed komorebic rejected the configuration before shutdown")?;
        for bar in &prepared.bars {
            // --aliases parses the full bar configuration and exits before opening a window.
            let mut check =
                self.invocation(&prepared, &prepared.programs[2], &["--aliases", "--config"]);
            check.arg(&bar.temp);
            process::capture(check, COMMAND_TIMEOUT)
                .context("installed komorebi-bar rejected the configuration before shutdown")?;
        }
        // Detect conflicting same-session installations before any stop or setting mutation.
        processes::find(&prepared.programs, false)?;
        Ok(prepared)
    }

    fn stop(&self, prepared: &Prepared) -> Result<()> {
        self.log.event("stopping managed processes")?;
        let timeout = 1000u32;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Desktop"),
                w!("LowLevelHooksTimeout"),
                REG_DWORD.0,
                Some((&timeout as *const u32).cast()),
                std::mem::size_of_val(&timeout) as u32,
            )
            .ok()?;
        }
        processes::stop(&prepared.programs, || {
            self.command(prepared, &["stop"], COMMAND_TIMEOUT)?;
            Ok(())
        })
    }

    fn recover(&self, prepared: &Prepared) -> Result<()> {
        let adapter = prepared
            .adapter
            .as_ref()
            .context("display recovery was not prepared")?;
        let pnputil = prepared
            .pnputil
            .as_ref()
            .context("PnPUtil was not prepared")?;
        self.log
            .event(format!("recovering display adapter {}", adapter.instance))?;
        let mut command = Command::new(pnputil);
        command
            .arg("/restart-device")
            .arg(display::adapter_argument(adapter)?);
        process::capture(command, Duration::from_secs(60))?;
        let mut stable = Stability::default();
        let mut last_sample = String::new();
        poll(Duration::from_secs(30), Duration::from_millis(200), |_| {
            let sample = display::healthy_adapters().and_then(|adapters| {
                let screens = display::screens()?;
                Ok(adapters.contains(adapter) && screens == prepared.screens)
            });
            let matches = match sample {
                Ok(matches) => {
                    last_sample = format!("adapter and screen geometry match: {matches}");
                    matches
                }
                Err(error) => {
                    last_sample = format!("{error:#}");
                    false
                }
            };
            Ok(stable.sample(matches, 5).then_some(()))
        })
        .with_context(|| {
            format!("waiting for display pipeline recovery; last sample: {last_sample}")
        })?;
        self.log
            .event("restarting Windows Night Light (DisplayEnhancementService)")?;
        let mut command = Command::new(env::current_exe()?);
        command.arg("night-light-worker");
        process::capture(command, Duration::from_secs(10))
            .context("bounded Night Light recovery")?;
        Ok(())
    }

    fn start(&self, prepared: &Prepared) -> Result<Job> {
        // The upstream launcher supplies the hidden interactive startup required by
        // komorebi's AllowSetForegroundWindow check. CREATE_NO_WINDOW is not equivalent.
        // Do not update watched files until the previous processes are gone.
        for bar in &prepared.bars {
            bar.publish()?;
        }
        prepared.startup.publish()?;
        self.log
            .event("starting komorebi with upstream background launcher")?;
        let mut command = self.invocation(
            prepared,
            &prepared.komorebic,
            &["start", "--clean-state", "--whkd", "--config"],
        );
        command.arg(&prepared.startup.path);
        if !prepared.bars.is_empty() {
            command.arg("--bar");
        }
        let mut attempt = process::start(command, &self.log.output()?)?;
        attempt.wait_success(LAUNCH_TIMEOUT)?;
        self.log.event(format!(
            "upstream launcher PID {} exited successfully; retaining descendants until verification",
            attempt.id()
        ))?;
        Ok(attempt)
    }

    fn verify(&self, prepared: &Prepared) -> Result<()> {
        self.log
            .event("waiting for configured monitors and managed processes")?;
        let mut failure = String::new();
        poll(STARTUP_TIMEOUT, Duration::from_millis(200), |remaining| {
            let running = processes::find(&prepared.programs, false)?;
            let [komorebi, whkd, bar] = &prepared.programs;
            let count = |path: &Path| running.iter().filter(|p| p.executable == path).count();
            for (path, expected) in [(komorebi, 1), (whkd, 1), (bar, prepared.bars.len())] {
                let actual = count(path);
                if !processes_ready(actual, expected)? {
                    failure = format!("{}: {actual} of {expected} running", path.display());
                    return Ok(None);
                }
            }
            let state = self.command(prepared, &["state"], remaining.min(Duration::from_secs(2)));
            match state.and_then(|json| {
                model::verify_state(&json, &prepared.screens, !prepared.bars.is_empty())
            }) {
                Ok(()) => Ok(Some(())),
                Err(error) => {
                    failure = format!("{error:#}");
                    Ok(None)
                }
            }
        })
        .with_context(|| format!("komorebi startup verification failed; last probe: {failure}"))?;
        ensure!(
            display::screens()? == prepared.screens,
            "physical monitor topology changed during startup"
        );
        self.log
            .event("verified monitors, layouts, and managed processes")
    }

    fn release(&self, attempt: Job) {
        attempt.release();
    }
    fn abort(&self, mut attempt: Job) -> Result<()> {
        attempt.terminate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        events: RefCell<Vec<&'static str>>,
        fail: Option<&'static str>,
    }
    impl Fake {
        fn stage(&self, stage: &'static str) -> Result<()> {
            self.events.borrow_mut().push(stage);
            ensure!(self.fail != Some(stage), "injected {stage} failure");
            Ok(())
        }
    }
    impl Backend for Fake {
        type Prepared = ();
        type Attempt = ();
        fn prepare(&self, _: bool) -> Result<()> {
            self.stage("prepare")
        }
        fn stop(&self, _: &()) -> Result<()> {
            self.stage("stop")
        }
        fn recover(&self, _: &()) -> Result<()> {
            self.stage("recover")
        }
        fn start(&self, _: &()) -> Result<()> {
            self.stage("start")
        }
        fn verify(&self, _: &()) -> Result<()> {
            self.stage("verify")
        }
        fn release(&self, _: ()) {
            self.stage("release").unwrap();
        }
        fn abort(&self, _: ()) -> Result<()> {
            self.stage("abort")
        }
    }

    #[test]
    fn readiness_waits_for_delayed_start_but_rejects_duplicate_processes() {
        assert!(processes_ready(0, 0).unwrap());
        assert!(processes_ready(1, 0).is_err());
        assert!(!processes_ready(2, 3).unwrap());
        assert!(processes_ready(3, 3).unwrap());
        assert!(processes_ready(2, 1).is_err());
    }

    #[test]
    fn ordinary_restart_never_recovers_display_and_releases_only_after_verification() {
        let fake = Fake {
            events: RefCell::default(),
            fail: None,
        };
        run(&fake, false).unwrap();
        assert_eq!(
            *fake.events.borrow(),
            ["prepare", "stop", "start", "verify", "release"]
        );
    }

    #[test]
    fn recovery_happens_between_stop_and_start_only_when_explicit() {
        let fake = Fake {
            events: RefCell::default(),
            fail: None,
        };
        run(&fake, true).unwrap();
        assert_eq!(
            *fake.events.borrow(),
            ["prepare", "stop", "recover", "start", "verify", "release"]
        );
    }

    #[test]
    fn preflight_failure_does_not_stop_anything() {
        let fake = Fake {
            events: RefCell::default(),
            fail: Some("prepare"),
        };
        assert!(run(&fake, true).is_err());
        assert_eq!(*fake.events.borrow(), ["prepare"]);
    }

    #[test]
    fn failed_verification_aborts_without_release() {
        let fake = Fake {
            events: RefCell::default(),
            fail: Some("verify"),
        };
        assert!(run(&fake, false).is_err());
        assert_eq!(
            *fake.events.borrow(),
            ["prepare", "stop", "start", "verify", "abort"]
        );
    }
}
