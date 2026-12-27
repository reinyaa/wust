use std::process::Command;

use serde::Deserialize;

use crate::session::{DesktopSession, SessionEnv};

#[derive(Debug, Deserialize)]
struct HyprMonitor {
    #[serde(default)]
    name: String,
    width: u32,
    height: u32,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    transform: u8,
}

#[derive(Debug, Deserialize)]
struct KScreenState {
    #[serde(default)]
    outputs: Vec<KScreenOutput>,
}

#[derive(Debug, Deserialize)]
struct KScreenOutput {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    priority: Option<u32>,
    #[serde(rename = "currentModeId", default)]
    current_mode_id: Option<String>,
    #[serde(default)]
    modes: Vec<KScreenMode>,
}

#[derive(Debug, Deserialize)]
struct KScreenMode {
    id: String,
    size: KScreenSize,
}

#[derive(Debug, Deserialize)]
struct KScreenSize {
    width: u32,
    height: u32,
}

/// Parses enabled monitor names from `hyprctl monitors -j`.
pub fn parse_hyprctl_monitor_names_json(json: &str) -> Vec<String> {
    let Ok(monitors) = serde_json::from_str::<Vec<HyprMonitor>>(json) else {
        return Vec::new();
    };
    monitors
        .into_iter()
        .filter(|monitor| !monitor.disabled && !monitor.name.trim().is_empty())
        .map(|monitor| monitor.name)
        .collect()
}

/// Returns enabled Hyprland monitor names, or an empty vec if querying fails.
pub fn query_hyprland_monitor_names() -> Vec<String> {
    command_stdout("hyprctl", &["monitors", "-j"])
        .map(|json| parse_hyprctl_monitor_names_json(&json))
        .unwrap_or_default()
}

/// Parses `hyprctl monitors -j` output, preferring the focused enabled monitor
/// and swapping dimensions for 90/270-degree transforms.
pub fn parse_hyprctl_monitors_json(json: &str) -> Option<(u32, u32)> {
    let monitors: Vec<HyprMonitor> = serde_json::from_str(json).ok()?;
    let selected = monitors
        .iter()
        .find(|monitor| !monitor.disabled && monitor.focused)
        .or_else(|| monitors.iter().find(|monitor| !monitor.disabled))?;
    if selected.width == 0 || selected.height == 0 {
        return None;
    }
    if matches!(selected.transform % 4, 1 | 3) {
        Some((selected.height, selected.width))
    } else {
        Some((selected.width, selected.height))
    }
}

/// Parses `kscreen-doctor -j` output, preferring the highest-priority enabled output.
pub fn parse_kscreen_doctor_json(json: &str) -> Option<(u32, u32)> {
    let state: KScreenState = serde_json::from_str(json).ok()?;
    let mut enabled: Vec<&KScreenOutput> = state
        .outputs
        .iter()
        .filter(|output| output.enabled)
        .collect();
    enabled.sort_by_key(|output| output.priority.unwrap_or(u32::MAX));

    for output in enabled {
        let mode_id = output.current_mode_id.as_deref()?;
        if let Some(mode) = output.modes.iter().find(|mode| mode.id == mode_id) {
            if mode.size.width > 0 && mode.size.height > 0 {
                return Some((mode.size.width, mode.size.height));
            }
        }
    }
    None
}

/// Parses `xrandr --current` output, preferring the primary connected output's active mode.
pub fn parse_xrandr_output(stdout: &str) -> Option<(u32, u32)> {
    let mut in_connected = false;
    let mut in_primary = false;
    let mut first_active: Option<(u32, u32)> = None;

    for line in stdout.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_connected = line.contains(" connected");
            in_primary = in_connected && line.contains(" primary ");
            continue;
        }
        if !in_connected || !line.contains('*') {
            continue;
        }
        let resolution = line.split_whitespace().next()?;
        let (w_str, h_str) = resolution.split_once('x')?;
        let width: u32 = w_str.parse().ok()?;
        let height: u32 = h_str.parse().ok()?;
        if width == 0 || height == 0 {
            continue;
        }
        if in_primary {
            return Some((width, height));
        }
        if first_active.is_none() {
            first_active = Some((width, height));
        }
    }

    first_active
}

fn command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Queries the primary display dimensions for the active Linux session.
pub fn query_primary_display_size(session: DesktopSession, env: &SessionEnv) -> Option<(u32, u32)> {
    match session {
        DesktopSession::Hyprland => {
            if let Some(json) = command_stdout("hyprctl", &["monitors", "-j"]) {
                if let Some(size) = parse_hyprctl_monitors_json(&json) {
                    return Some(size);
                }
            }
        }
        DesktopSession::KdePlasma => {
            if let Some(json) = command_stdout("kscreen-doctor", &["-j"]) {
                if let Some(size) = parse_kscreen_doctor_json(&json) {
                    return Some(size);
                }
            }
        }
        DesktopSession::Gnome | DesktopSession::WlrootsWayland | DesktopSession::X11 => {}
    }

    if env.has_x11() {
        if let Some(stdout) = command_stdout("xrandr", &["--current"]) {
            if let Some(size) = parse_xrandr_output(&stdout) {
                return Some(size);
            }
        }
    }

    None
}
