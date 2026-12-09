//! Subprocess transport for typed selection results.

use crate::{
    dialog_command, set_wayland_environment, ui, DialogProcess, SelectionConfig, SelectionResult,
};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::process::{ExitStatus, Stdio};

// Legacy parents interpret every code outside 0..=2 as Error.
const SELECTION_EXIT: i32 = 4;
const CANCELLED_EXIT: i32 = 5;
const MAX_SELECTION_BYTES: u64 = 128;

/// A cancellable child that returns typed selection results.
pub struct SelectionProcess {
    process: DialogProcess,
    config: SelectionConfig,
    result: Option<SelectionResult>,
}

impl SelectionProcess {
    /// Wait for the child and read its selection (if any).
    pub fn wait(&mut self) -> SelectionResult {
        if let Some(result) = self.result {
            return result;
        }
        let status = self.process.child.as_mut().expect("child").wait();
        match status {
            Ok(status) => self.read_result(status),
            Err(_) => SelectionResult::Error,
        }
    }

    /// Poll for child completion without blocking while the child runs.
    pub fn try_wait(&mut self) -> io::Result<Option<SelectionResult>> {
        if let Some(result) = self.result {
            return Ok(Some(result));
        }
        let status = self.process.child.as_mut().expect("child").try_wait()?;
        Ok(status.map(|status| self.read_result(status)))
    }

    /// Kill and reap the child. The same lock-recovery restriction as DialogProcess applies.
    pub fn cancel(&mut self) -> SelectionResult {
        if let Some(result) = self.result {
            return result;
        }
        let result = match self.process.cancel() {
            crate::DialogResult::Cancelled => SelectionResult::Cancelled,
            _ => SelectionResult::Error,
        };
        self.result = Some(result);
        result
    }

    fn read_result(&mut self, status: ExitStatus) -> SelectionResult {
        let result = if status.code() == Some(SELECTION_EXIT) {
            let child = self.process.child.as_mut().expect("child");
            let stdout = child.stdout.as_mut().expect("piped stdout");
            read_selection_payload(stdout, &self.config)
        } else {
            decode_result(status.code(), &[], &self.config)
        };
        self.result = Some(result);
        result
    }
}

fn read_selection_payload(stdout: impl Read, config: &SelectionConfig) -> SelectionResult {
    // Selection IDs are u32, so valid MessagePack payloads are small.
    let mut bytes = Vec::new();
    if stdout
        .take(MAX_SELECTION_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return SelectionResult::Error;
    }
    if bytes.len() as u64 > MAX_SELECTION_BYTES {
        return SelectionResult::Error;
    }
    decode_result(Some(SELECTION_EXIT), &bytes, config)
}

fn encode_result(result: SelectionResult) -> (i32, Vec<u8>) {
    match result {
        SelectionResult::Choice { .. } | SelectionResult::Selected { .. } => (
            SELECTION_EXIT,
            rmp_serde::to_vec(&result).expect("serialize selection result"),
        ),
        SelectionResult::Denied => (1, Vec::new()),
        SelectionResult::Timeout => (2, Vec::new()),
        SelectionResult::Error => (3, Vec::new()),
        SelectionResult::Cancelled => (CANCELLED_EXIT, Vec::new()),
    }
}

fn decode_result(code: Option<i32>, bytes: &[u8], config: &SelectionConfig) -> SelectionResult {
    match code {
        Some(SELECTION_EXIT) => {
            let mut cursor = io::Cursor::new(bytes);
            let Ok(result) = rmp_serde::from_read(&mut cursor) else {
                return SelectionResult::Error;
            };
            if cursor.position() == bytes.len() as u64 && config.accepts(result) {
                return result;
            }
            SelectionResult::Error
        }
        Some(1) => SelectionResult::Denied,
        Some(2) => SelectionResult::Timeout,
        Some(CANCELLED_EXIT) => SelectionResult::Cancelled,
        // A legacy confirmation (0) is not a typed selection.
        _ => SelectionResult::Error,
    }
}

/// Spawn a typed selection dialog with a private stdout result pipe.
pub fn spawn_selection_dialog(
    config: &SelectionConfig,
    uid: u32,
    gid: u32,
    env: &HashMap<String, String>,
    request_id: Option<&str>,
) -> io::Result<SelectionProcess> {
    config
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let child = dialog_command(&config.to_bytes(), uid, gid, env, request_id)
        .stdout(Stdio::piped())
        .spawn()?;
    Ok(SelectionProcess {
        process: DialogProcess::new(child),
        config: config.clone(),
        result: None,
    })
}

/// Spawn and wait for a typed selection dialog.
pub fn show_selection_dialog(
    config: &SelectionConfig,
    uid: u32,
    gid: u32,
    env: &HashMap<String, String>,
) -> SelectionResult {
    match spawn_selection_dialog(config, uid, gid, env, None) {
        Ok(mut dialog) => dialog.wait(),
        Err(_) => SelectionResult::Error,
    }
}

/// Run a typed selection dialog inline and block until completion.
pub fn show_selection_dialog_inline(
    config: SelectionConfig,
    env: &HashMap<String, String>,
) -> SelectionResult {
    set_wayland_environment(env);
    ui::run_selection(config)
}

/// Run a typed selection dialog inline in a thread.
pub fn show_selection_dialog_async(
    config: SelectionConfig,
    env: HashMap<String, String>,
) -> std::thread::JoinHandle<SelectionResult> {
    std::thread::spawn(move || show_selection_dialog_inline(config, &env))
}

pub(crate) fn run_selection_dialog(config: SelectionConfig) -> ! {
    let (code, bytes) = encode_result(ui::run_selection(config));
    if !bytes.is_empty() {
        let mut stdout = io::stdout().lock();
        if let Err(error) = stdout.write_all(&bytes).and_then(|()| stdout.flush()) {
            eprintln!("session-dialog: failed to write selection result: {error}");
            std::process::exit(3);
        }
    }
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{choice_config, picker_config};
    use crate::{DecisionId, DestinationStepId, LifetimeId};
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn selection_result_codes_round_trip() {
        let config = choice_config();
        for result in [
            SelectionResult::Choice {
                decision_id: DecisionId(42),
            },
            SelectionResult::Choice {
                decision_id: DecisionId(99),
            },
            SelectionResult::Denied,
            SelectionResult::Timeout,
            SelectionResult::Error,
            SelectionResult::Cancelled,
        ] {
            let (code, bytes) = encode_result(result);
            assert_eq!(decode_result(Some(code), &bytes, &config), result);
            assert_ne!(code, 0);
        }
        let config = picker_config();
        let result = SelectionResult::Selected {
            destination_step_id: DestinationStepId(30),
            lifetime_id: LifetimeId(9),
        };
        let (code, bytes) = encode_result(result);
        assert_eq!(decode_result(Some(code), &bytes, &config), result);
        assert_eq!(
            crate::exit_status_to_result(ExitStatus::from_raw(code << 8)),
            crate::DialogResult::Error
        );
    }

    #[test]
    fn legacy_exit_codes_remain_unchanged() {
        for (code, expected) in [
            (0, crate::DialogResult::Confirmed),
            (1, crate::DialogResult::Denied),
            (2, crate::DialogResult::Timeout),
            (3, crate::DialogResult::Error),
            (4, crate::DialogResult::Error),
            (5, crate::DialogResult::Error),
        ] {
            assert_eq!(
                crate::exit_status_to_result(ExitStatus::from_raw(code << 8)),
                expected
            );
        }
    }

    #[test]
    fn subprocess_wait_reads_piped_selection_and_caches_it() {
        let result = SelectionResult::Selected {
            destination_step_id: DestinationStepId(30),
            lifetime_id: LifetimeId(9),
        };
        let (code, bytes) = encode_result(result);
        let escaped: String = bytes.iter().map(|byte| format!("\\0{byte:03o}")).collect();
        let child = std::process::Command::new("/usr/bin/sh")
            .args([
                "-c",
                "printf '%b' \"$1\"; exit \"$2\"",
                "selection-test",
                &escaped,
                &code.to_string(),
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut dialog = SelectionProcess {
            process: DialogProcess::new(child),
            config: picker_config(),
            result: None,
        };
        assert_eq!(dialog.wait(), result);
        assert_eq!(dialog.try_wait().unwrap(), Some(result));
        assert_eq!(dialog.wait(), result);
    }

    #[test]
    fn unmapped_or_malformed_selections_fail_closed() {
        let config = choice_config();
        let (code, bytes) = encode_result(SelectionResult::Choice {
            decision_id: DecisionId(123),
        });
        assert_eq!(
            decode_result(Some(code), &bytes, &config),
            SelectionResult::Error
        );
        assert_eq!(
            decode_result(Some(code), b"invalid", &config),
            SelectionResult::Error
        );
        assert_eq!(decode_result(Some(0), &[], &config), SelectionResult::Error);
        let (code, mut bytes) = encode_result(SelectionResult::Choice {
            decision_id: DecisionId(42),
        });
        bytes.push(0);
        assert_eq!(
            decode_result(Some(code), &bytes, &config),
            SelectionResult::Error
        );
    }
}
