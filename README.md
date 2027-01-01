# window-manager-config

Windows uses [komorebi][komorebi] and [whkd][whkd] with native Rust restart and cursor helpers.
Linux uses [Sway](sway/config) with [kanshi](kanshi/config) for the laptop and the three portrait displays.

Monitors are detected automatically. Each uses workspace 0 with Columns on landscape monitors and Rows otherwise. Classic console windows and Office documents are managed; Classic Outlook and Office helper windows are excluded.

## Setup

For the cross-monitor minimize fix, run `cargo build --locked --release -p komorebi --bin komorebi` in the [komorebi fork](https://github.com/expgolemclone/komorebi/tree/5cebebb3b1e88afe0a0bb16fd20a8fb077dcaaf8). Run `komorebic stop`, replace the installed `komorebi.exe` with the fork's `target/release/komorebi.exe`, then run the scheduled task.

The scheduled task `\komorebi` is managed by [task-management](https://github.com/expgolemclone/task-management). It runs the installed helper through `task-runner.exe`, elevated, after logon. Register or update it locally with the selected deployment profile. [AutoHotkey](https://github.com/expgolemclone/input-config) owns monitor-change restart requests, not this helper.

Restart validates the configuration before stopping komorebi, then verifies the daemons and layouts. Link `appearance.local.json` to [glass.json](glass.json) to enable one translucent bar per monitor and the glass window style on this PC. Remove the link and restart to restore the defaults. Logs: `%LOCALAPPDATA%/komorebi/restart.log`.

The `--recover-display` option additionally resets the display adapter and restarts the Night Light service. Use only for deliberate graphics recovery; displays briefly go dark.

See [whkdrc](whkdrc) for all bindings. Directional focus moves the cursor to the bottom center only once the selected window is in the foreground.

## Tests

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets --features live-tests -- -D warnings
cargo test --locked --release --features process-tests
```

```powershell
cargo test --locked --release --features live-tests --test live --test process
```

[komorebi]: https://github.com/LGUG2Z/komorebi
[whkd]: https://github.com/LGUG2Z/whkd
