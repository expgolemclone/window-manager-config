# window-manager-config

Windows uses [komorebi][komorebi] and [whkd][whkd] with native Rust restart and cursor helpers.
[Linux links](linux.json) configure [SwayFX](sway/config), [Noctalia](noctalia/config.toml) and [kanshi](kanshi/config). The [NixOS overlay](https://github.com/expgolemclone/nixos-config/blob/main/system/continuous-corners.nix) supplies the search layout, switcher frames, short night light schedules and continuous corners.

Monitors are detected automatically. Each uses workspace 0 with Columns on landscape monitors and Rows otherwise. Classic console windows and Office documents are managed; Classic Outlook and Office helper windows are excluded.

## Setup

For the cross-monitor minimize fix, run `cargo build --locked --release -p komorebi --bin komorebi` in the [komorebi fork](https://github.com/expgolemclone/komorebi/tree/5cebebb3b1e88afe0a0bb16fd20a8fb077dcaaf8). Run `komorebic stop`, replace the installed `komorebi.exe` with the fork's `target/release/komorebi.exe`, then run the scheduled task.

The scheduled task `\komorebi` is managed by [task-management](https://github.com/expgolemclone/task-management). It runs the installed helper through `task-runner.exe`, elevated, after logon. Register or update it locally with the selected deployment profile and `windows` as the configuration directory. [AutoHotkey](https://github.com/expgolemclone/input-config) owns monitor-change restart requests, not this helper.

Restart validates the generated monitor configuration, asks komorebi to restore hidden windows and stop, then verifies the new daemons and layouts. It does not reset displays or start komorebi-bar. Logs: `%LOCALAPPDATA%/komorebi/restart.log`.

The `--recover-display` option additionally resets the display adapter and restarts the Night Light service. Use only for deliberate graphics recovery; displays briefly go dark.

See [whkdrc](windows/whkdrc) for all bindings. Directional focus moves the cursor to the bottom center once the window is in the foreground. Alt+Shift+O reloads the merged configuration without stopping komorebi.

## Windows appearance

Build the current helper with `cargo build --locked --release --bins` and select it in mise before updating the task. A checkout alone does not enable the glass profile.

Install the [listed mods](windows/appearance.json) in Windhawk. From the repository root as administrator, run `cargo run --locked --release --bin apply-appearance`, then `Start-ScheduledTask -TaskName komorebi`. This applies [Windhawk settings](windows/windhawk) to the listed shell hosts, sets the desktop, links the [glass profile](windows/glass.json) generated with the [shared palette](theme/tahoe.json) and replaces the current user's [Start pins](windows/start-pins.json) once at sign-in on Windows 11 24H2 with KB5062660 or later. Restart Windhawk in tray mode if the host list changed.

[Continuous corners](RULES.md) require Windhawk 1.7.3 x64 in Program Files. The helper builds the pinned stylers and menu renderer with Windhawk's compiler, keeping the original DLLs. Use `cargo run --locked --release --bin apply-appearance -- --windhawk-only` for shell updates alone. Add `--stock-corners` to restore the original renderers. Suspended hosts pick up changes when resumed.

Edit the JSON files and reapply, not the registry. The [Dark MacDock edge fix](https://github.com/ramensoftware/windows-11-taskbar-styling-guide/tree/main/Themes/OS26%20Liquid%20Glass#dark-macdock-variant) keeps the bottom edge reachable without reserving space. Restart checks auto-hide while the local link exists. Remove `windows/glass.local.json` and restart the task to disable the window styling. Restore desktop personalization and Windhawk separately from your pre-apply backup.

## Tests

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets --features live-tests -- -D warnings
cargo test --locked --release --features process-tests
```

```powershell
cargo test --locked --release --features live-tests --bin apply-appearance --test live --test process
```

[komorebi]: https://github.com/LGUG2Z/komorebi
[whkd]: https://github.com/LGUG2Z/whkd
