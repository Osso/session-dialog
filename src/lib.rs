//! Session-lock confirmation dialogs for Wayland
//!
//! This library provides secure full-screen confirmation dialogs using
//! the ext-session-lock Wayland protocol. Designed for privilege escalation
//! daemons (authd) and application firewalls.
//!
//! # Usage
//!
//! For daemons that need to show confirmation dialogs:
//!
//! ```ignore
//! use session_dialog::{DialogConfig, DialogKind, show_dialog};
//! use std::collections::HashMap;
//!
//! let config = DialogConfig {
//!     kind: DialogKind::PrivilegeEscalation {
//!         command: "/usr/bin/pacman -Syu".into(),
//!     },
//!     timeout_secs: None,
//! };
//!
//! let env: HashMap<String, String> = HashMap::new();
//! let result = show_dialog(&config, 1000, 1000, &env);
//! ```

mod selection;
#[cfg(not(coverage))]
mod selection_process;
#[cfg(not(coverage))]
mod ui;

pub use selection::{
    DecisionId, DestinationStep, DestinationStepId, LabeledChoice, LifetimeId, SelectionConfig,
    SelectionKind, SelectionResult,
};
#[cfg(not(coverage))]
pub use selection_process::{
    show_selection_dialog, show_selection_dialog_async, show_selection_dialog_inline,
    spawn_selection_dialog, SelectionProcess,
};

use serde::{Deserialize, Serialize};
#[cfg(not(coverage))]
use std::collections::HashMap;
#[cfg(not(coverage))]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
#[cfg(not(coverage))]
use std::process::{Child, Command, ExitStatus};
#[cfg(not(coverage))]
use std::sync::OnceLock;
#[cfg(not(coverage))]
use std::time::Instant;

/// Environment variable carrying the caller's request correlation identifier.
pub const REQUEST_ID_ENV: &str = "SESSION_DIALOG_REQUEST_ID";

#[cfg(not(coverage))]
static STAGE_START: OnceLock<Instant> = OnceLock::new();

/// Result of showing a confirmation dialog
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogResult {
    /// User confirmed the action
    Confirmed,
    /// User denied the action
    Denied,
    /// Dialog timed out
    Timeout,
    /// Error showing dialog
    Error,
    /// Dialog was cancelled by its caller
    Cancelled,
}

/// Type of confirmation dialog to show
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DialogKind {
    /// Privilege escalation (authd/sudo replacement)
    PrivilegeEscalation {
        /// Command requesting elevation
        command: String,
    },
    /// Network connection request (application firewall)
    NetworkConnection {
        /// Process name requesting connection
        process: String,
        /// Process path
        process_path: PathBuf,
        /// Destination address
        destination: String,
        /// Port number
        port: u16,
        /// Protocol (TCP/UDP)
        protocol: String,
    },
    /// Generic confirmation
    Generic {
        /// Title text
        title: String,
        /// Main message
        message: String,
        /// Detail/command text
        detail: String,
    },
}

/// Configuration for a dialog
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogConfig {
    /// Type of dialog to show
    pub kind: DialogKind,
    /// Optional timeout in seconds (None = no timeout)
    pub timeout_secs: Option<u32>,
}

impl DialogConfig {
    /// Serialize config to msgpack bytes
    pub fn to_bytes(&self) -> Vec<u8> {
        rmp_serde::to_vec(self).expect("serialize config")
    }

    /// Deserialize config from msgpack bytes
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, rmp_serde::decode::Error> {
        rmp_serde::from_slice(bytes)
    }

    /// Get the title for this dialog kind
    pub fn title(&self) -> &str {
        match &self.kind {
            DialogKind::PrivilegeEscalation { .. } => "Authorization Required",
            DialogKind::NetworkConnection { .. } => "Network Connection Request",
            DialogKind::Generic { title, .. } => title,
        }
    }

    /// Get the subtitle/description for this dialog kind
    pub fn subtitle(&self) -> &str {
        match &self.kind {
            DialogKind::PrivilegeEscalation { .. } => "An application wants to run as root:",
            DialogKind::NetworkConnection { .. } => "An application wants to connect to:",
            DialogKind::Generic { message, .. } => message,
        }
    }

    /// Get the detail text (command, connection info, etc.)
    pub fn detail(&self) -> String {
        match &self.kind {
            DialogKind::PrivilegeEscalation { command } => command.clone(),
            DialogKind::NetworkConnection {
                process,
                destination,
                port,
                protocol,
                ..
            } => format!("{} → {}:{} ({})", process, destination, port, protocol),
            DialogKind::Generic { detail, .. } => detail.clone(),
        }
    }
}

/// Wayland environment variables needed for dialog
pub const WAYLAND_ENV_VARS: &[&str] = &[
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Running child-process dialog that can be waited on or cancelled.
#[cfg(not(coverage))]
pub struct DialogProcess {
    child: Option<Child>,
}

#[cfg(not(coverage))]
impl Drop for DialogProcess {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };

        match child.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) => {
                let _ = std::thread::Builder::new()
                    .name("session-dialog-reaper".to_string())
                    .spawn(move || {
                        let _ = child.wait();
                    });
            }
            Err(_) => {}
        }
    }
}

#[cfg(not(coverage))]
impl DialogProcess {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    /// Wait for the dialog process and map its exit status.
    pub fn wait(&mut self) -> DialogResult {
        let Some(child) = self.child.as_mut() else {
            return DialogResult::Error;
        };

        child
            .wait()
            .map(exit_status_to_result)
            .unwrap_or(DialogResult::Error)
    }

    /// Check whether the dialog process has exited without blocking.
    pub fn try_wait(&mut self) -> Result<Option<DialogResult>, std::io::Error> {
        let Some(child) = self.child.as_mut() else {
            return Ok(Some(DialogResult::Error));
        };

        child
            .try_wait()
            .map(|status| status.map(exit_status_to_result))
    }

    /// Kill and reap the dialog process.
    pub fn cancel(&mut self) -> DialogResult {
        let Some(child) = self.child.as_mut() else {
            return DialogResult::Error;
        };
        if child.kill().is_err() {
            return DialogResult::Error;
        }

        match child.wait() {
            Ok(_) => DialogResult::Cancelled,
            Err(_) => DialogResult::Error,
        }
    }
}

#[cfg(not(coverage))]
fn exit_status_to_result(status: ExitStatus) -> DialogResult {
    match status.code() {
        Some(0) => DialogResult::Confirmed,
        Some(1) => DialogResult::Denied,
        Some(2) => DialogResult::Timeout,
        _ => DialogResult::Error,
    }
}

/// Initialize the monotonic clock used by stage logs.
#[cfg(not(coverage))]
pub fn initialize_stage_logging() {
    STAGE_START.get_or_init(Instant::now);
}

/// Emit a request-correlated stage with monotonic elapsed milliseconds.
#[cfg(not(coverage))]
pub fn log_stage(stage: &str) {
    let elapsed_ms = STAGE_START.get_or_init(Instant::now).elapsed().as_millis();
    let request_id = std::env::var(REQUEST_ID_ENV).unwrap_or_else(|_| "none".to_string());
    eprintln!(
        "session-dialog request_id={} elapsed_ms={} stage={}",
        request_id, elapsed_ms, stage
    );
}

/// Spawn a cancellable session-dialog child process.
#[cfg(not(coverage))]
pub fn spawn_dialog(
    config: &DialogConfig,
    uid: u32,
    gid: u32,
    env: &HashMap<String, String>,
    request_id: Option<&str>,
) -> Result<DialogProcess, std::io::Error> {
    dialog_command(&config.to_bytes(), uid, gid, env, request_id)
        .spawn()
        .map(DialogProcess::new)
}

#[cfg(not(coverage))]
fn dialog_command(
    config_bytes: &[u8],
    uid: u32,
    gid: u32,
    env: &HashMap<String, String>,
    request_id: Option<&str>,
) -> Command {
    let dialog_bin = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join("session-dialog")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("/usr/bin/session-dialog"));

    let config_b64 = base64_encode(config_bytes);
    let mut command = Command::new(dialog_bin);
    command
        .arg("--config")
        .arg(config_b64)
        .uid(uid)
        .gid(gid)
        .envs(
            WAYLAND_ENV_VARS
                .iter()
                .filter_map(|&key| env.get(key).map(|value| (key, value))),
        );

    if let Some(request_id) = request_id {
        command.env(REQUEST_ID_ENV, request_id);
    }

    command
}

/// Show a confirmation dialog by spawning the session-dialog binary
///
/// This spawns the dialog binary with dropped privileges (caller's UID/GID)
/// and the necessary Wayland environment variables.
///
/// # Arguments
/// * `config` - Dialog configuration
/// * `uid` - User ID to run dialog as
/// * `gid` - Group ID to run dialog as
/// * `env` - Environment variables (must include WAYLAND_DISPLAY, XDG_RUNTIME_DIR)
///
/// # Returns
/// DialogResult indicating user's choice or error
#[cfg(not(coverage))]
pub fn show_dialog(
    config: &DialogConfig,
    uid: u32,
    gid: u32,
    env: &HashMap<String, String>,
) -> DialogResult {
    match spawn_dialog(config, uid, gid, env, None) {
        Ok(mut dialog) => dialog.wait(),
        Err(_) => DialogResult::Error,
    }
}

/// Run the dialog UI (called by the binary, not by library users)
///
/// This function takes over the process and displays the session-lock dialog.
/// It exits with code 0 (confirmed), 1 (denied), 2 (timeout), or 3 (error).
#[cfg(not(coverage))]
pub fn run_dialog(config: DialogConfig) -> ! {
    let result = ui::run(config);
    let code = match result {
        DialogResult::Confirmed => 0,
        DialogResult::Denied => 1,
        DialogResult::Timeout => 2,
        DialogResult::Error | DialogResult::Cancelled => 3,
    };
    std::process::exit(code);
}

#[cfg(not(coverage))]
enum WireConfig {
    Confirmation(DialogConfig),
    Selection(SelectionConfig),
}

#[cfg(not(coverage))]
fn decode_wire_config(bytes: &[u8]) -> Result<WireConfig, rmp_serde::decode::Error> {
    // The kind tags are disjoint. Preserve the exact legacy configuration encoding.
    if let Ok(config) = DialogConfig::from_bytes(bytes) {
        return Ok(WireConfig::Confirmation(config));
    }
    SelectionConfig::from_bytes(bytes).map(WireConfig::Selection)
}

/// Decode and run either wire configuration. Used by the dialog executable.
#[cfg(not(coverage))]
pub fn run_dialog_bytes(bytes: &[u8]) -> ! {
    let config = decode_wire_config(bytes).unwrap_or_else(|error| {
        eprintln!("session-dialog: failed to parse config: {error}");
        std::process::exit(3);
    });
    log_stage("config_decoded");
    match config {
        WireConfig::Confirmation(config) => run_dialog(config),
        WireConfig::Selection(config) => selection_process::run_selection_dialog(config),
    }
}

/// Show the dialog inline without forking
///
/// Sets the necessary Wayland environment variables and runs the dialog
/// in the current process. This blocks until the user responds.
///
/// # Arguments
/// * `config` - Dialog configuration
/// * `env` - Environment variables (must include WAYLAND_DISPLAY, XDG_RUNTIME_DIR)
///
/// # Returns
/// DialogResult indicating user's choice
///
/// # Note
/// This works even when running as root, as long as the Wayland env vars are correct.
#[cfg(not(coverage))]
pub fn show_dialog_inline(
    config: DialogConfig,
    env: &std::collections::HashMap<String, String>,
) -> DialogResult {
    set_wayland_environment(env);
    ui::run(config)
}

#[cfg(not(coverage))]
fn set_wayland_environment(env: &HashMap<String, String>) {
    // Force Wayland backend, skip X11 fallback
    std::env::set_var("WINIT_UNIX_BACKEND", "wayland");
    for key in WAYLAND_ENV_VARS {
        if let Some(val) = env.get(*key) {
            std::env::set_var(key, val);
        }
    }
}

/// Show the dialog in a separate thread
///
/// Spawns a new thread to run the dialog, allowing the caller to continue
/// other work. Returns a handle that can be joined to get the result.
///
/// # Arguments
/// * `config` - Dialog configuration
/// * `env` - Environment variables (must include WAYLAND_DISPLAY, XDG_RUNTIME_DIR)
///
/// # Returns
/// JoinHandle that resolves to DialogResult
#[cfg(not(coverage))]
pub fn show_dialog_async(
    config: DialogConfig,
    env: std::collections::HashMap<String, String>,
) -> std::thread::JoinHandle<DialogResult> {
    std::thread::spawn(move || show_dialog_inline(config, &env))
}

// Simple base64 encoding (no external dependency)
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut encoded = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);

        let combined = ((first as u32) << 16) | ((second as u32) << 8) | third as u32;
        encoded.push(ALPHABET[((combined >> 18) & 0x3F) as usize] as char);
        encoded.push(ALPHABET[((combined >> 12) & 0x3F) as usize] as char);

        if chunk.len() > 1 {
            encoded.push(ALPHABET[((combined >> 6) & 0x3F) as usize] as char);
        } else {
            encoded.push('=');
        }

        if chunk.len() > 2 {
            encoded.push(ALPHABET[(combined & 0x3F) as usize] as char);
        } else {
            encoded.push('=');
        }
    }

    encoded
}

/// Decode base64 string to bytes
pub fn base64_decode(s: &str) -> Result<Vec<u8>, &'static str> {
    fn decode_char(c: u8) -> Result<u8, &'static str> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            b'=' => Ok(0),
            _ => Err("invalid base64 character"),
        }
    }

    let bytes = s.as_bytes();
    let mut result = Vec::with_capacity(bytes.len() * 3 / 4);

    for chunk in bytes.chunks(4) {
        if chunk.len() < 4 {
            return Err("invalid base64 length");
        }

        let a = decode_char(chunk[0])?;
        let b = decode_char(chunk[1])?;
        let c = decode_char(chunk[2])?;
        let d = decode_char(chunk[3])?;

        result.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            result.push((b << 4) | (c >> 2));
        }
        if chunk[3] != b'=' {
            result.push((c << 6) | d);
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn privilege_config(command: &str) -> DialogConfig {
        DialogConfig {
            kind: DialogKind::PrivilegeEscalation {
                command: command.to_string(),
            },
            timeout_secs: Some(30),
        }
    }

    fn network_config() -> DialogConfig {
        DialogConfig {
            kind: DialogKind::NetworkConnection {
                process: "firefox".to_string(),
                process_path: "/usr/lib/firefox/firefox".into(),
                destination: "api.example.com".to_string(),
                port: 443,
                protocol: "TCP".to_string(),
            },
            timeout_secs: None,
        }
    }

    #[test]
    fn dropping_dialog_process_preserves_and_reaps_child() {
        let child = Command::new("/usr/bin/sleep").arg("0.2").spawn().unwrap();
        let pid = child.id();
        let process_path = PathBuf::from(format!("/proc/{pid}"));

        drop(DialogProcess::new(child));

        assert!(
            process_path.exists(),
            "dialog child {pid} was killed on drop"
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while process_path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!process_path.exists(), "dialog child {pid} was not reaped");
    }

    #[test]
    fn dialog_process_cancellation_kills_and_reaps_child() {
        let child = Command::new("/usr/bin/sleep").arg("30").spawn().unwrap();
        let mut dialog = DialogProcess::new(child);

        assert_eq!(dialog.try_wait().unwrap(), None);
        assert_eq!(dialog.cancel(), DialogResult::Cancelled);
        assert!(dialog.child.as_mut().unwrap().try_wait().unwrap().is_some());
    }

    #[test]
    fn dialog_result_round_trips_through_msgpack() {
        for result in [
            DialogResult::Confirmed,
            DialogResult::Denied,
            DialogResult::Timeout,
            DialogResult::Error,
            DialogResult::Cancelled,
        ] {
            let bytes = rmp_serde::to_vec(&result).unwrap();
            let decoded: DialogResult = rmp_serde::from_slice(&bytes).unwrap();
            assert_eq!(decoded, result);
        }
    }

    #[test]
    fn privilege_config_text_is_derived_from_kind() {
        let config = privilege_config("/usr/bin/pacman -Syu");

        assert_eq!(config.title(), "Authorization Required");
        assert_eq!(config.subtitle(), "An application wants to run as root:");
        assert_eq!(config.detail(), "/usr/bin/pacman -Syu");
    }

    #[test]
    fn network_config_text_is_derived_from_kind() {
        let config = network_config();

        assert_eq!(config.title(), "Network Connection Request");
        assert_eq!(config.subtitle(), "An application wants to connect to:");
        assert_eq!(
            config.detail(),
            "firefox \u{2192} api.example.com:443 (TCP)"
        );
    }

    #[test]
    fn generic_config_text_is_derived_from_kind() {
        let config = DialogConfig {
            kind: DialogKind::Generic {
                title: "Confirm action".to_string(),
                message: "Allow this operation?".to_string(),
                detail: "operation-id=123".to_string(),
            },
            timeout_secs: None,
        };

        assert_eq!(config.title(), "Confirm action");
        assert_eq!(config.subtitle(), "Allow this operation?");
        assert_eq!(config.detail(), "operation-id=123");
    }

    #[test]
    fn config_round_trips_through_msgpack() {
        let original = network_config();
        let decoded = DialogConfig::from_bytes(&original.to_bytes()).unwrap();

        assert_eq!(decoded.title(), original.title());
        assert_eq!(decoded.subtitle(), original.subtitle());
        assert_eq!(decoded.detail(), original.detail());
        assert_eq!(decoded.timeout_secs, original.timeout_secs);
    }

    #[test]
    fn new_binary_dispatch_accepts_legacy_and_selection_kind_tags() {
        // Legacy MessagePack encoding of PrivilegeEscalation { command: "id" }, timeout 30.
        let old_bytes = b"\x92\x81\xb3PrivilegeEscalation\x91\xa2id\x1e";
        let legacy = privilege_config("id");
        assert_eq!(legacy.to_bytes(), old_bytes);
        let WireConfig::Confirmation(decoded) = decode_wire_config(old_bytes).unwrap() else {
            panic!("legacy config was not dispatched as confirmation");
        };
        assert_eq!(decoded.detail(), "id");
        assert_eq!(decoded.timeout_secs, Some(30));
        for config in [
            selection::tests::choice_config(),
            selection::tests::picker_config(),
        ] {
            let WireConfig::Selection(decoded) = decode_wire_config(&config.to_bytes()).unwrap()
            else {
                panic!("selection config was not dispatched as selection");
            };
            assert_eq!(decoded, config);
        }
    }

    #[test]
    fn config_bytes_round_trip_through_base64() {
        let config = privilege_config("echo hi");
        let encoded = base64_encode(&config.to_bytes());
        let decoded = DialogConfig::from_bytes(&base64_decode(&encoded).unwrap()).unwrap();

        assert_eq!(decoded.title(), config.title());
        assert_eq!(decoded.detail(), config.detail());
        assert_eq!(decoded.timeout_secs, config.timeout_secs);
    }

    #[test]
    fn base64_encode_matches_standard_padding_cases() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
    }

    #[test]
    fn base64_decode_matches_standard_padding_cases() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
    }

    #[test]
    fn base64_decode_rejects_invalid_input() {
        assert_eq!(base64_decode("abc").unwrap_err(), "invalid base64 length");
        assert_eq!(
            base64_decode("Zm?=").unwrap_err(),
            "invalid base64 character"
        );
    }
}
