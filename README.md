# session-dialog

[![CI](https://github.com/Osso/session-dialog/actions/workflows/ci.yml/badge.svg)](https://github.com/Osso/session-dialog/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Wayland session-lock confirmation dialogs using iced.

## Features

- Session-lock based dialogs (locks screen during confirmation)
- Privilege escalation, network, and generic confirmation prompts
- Typed decision and network scope/lifetime selection prompts
- Configurable timeout support
- Blocking, inline-thread, and cancellable child-process APIs
- MessagePack configuration encoding for the `session-dialog` binary

## Usage

```rust
use session_dialog::{DialogConfig, DialogKind, DialogResult};
use std::collections::HashMap;

let config = DialogConfig {
    kind: DialogKind::PrivilegeEscalation {
        command: "pacman -Syu".to_string(),
    },
    timeout_secs: Some(30),
};
let env = HashMap::new();

let result = session_dialog::show_dialog(&config, 1000, 1000, &env);
match result {
    DialogResult::Confirmed => println!("User confirmed"),
    DialogResult::Denied => println!("User denied"),
    DialogResult::Timeout => println!("Dialog timed out"),
    DialogResult::Cancelled => println!("Dialog cancelled"),
    DialogResult::Error => println!("Dialog error"),
}
```

`show_dialog` blocks until the child exits. `show_dialog_async` runs the inline UI
in a thread and returns a `JoinHandle`; it cannot be externally cancelled.

## Typed selection prompts

The selection API is separate from the legacy confirmation API. Existing
`DialogKind`, `DialogConfig`, `DialogResult` and function signatures are unchanged.

```rust
use session_dialog::{DecisionId, LabeledChoice, SelectionConfig, SelectionKind, SelectionResult};
use std::collections::HashMap;

let config = SelectionConfig {
    kind: SelectionKind::Choice {
        title: "Access request".into(),
        message: "An application requests access".into(),
        detail: "read this file".into(),
        decisions: vec![
            LabeledChoice { id: DecisionId(10), label: "Allow once".into() },
            LabeledChoice { id: DecisionId(20), label: "Allow for this Pi session".into() },
            LabeledChoice { id: DecisionId(30), label: "Deny".into() },
        ],
        deny: DecisionId(30),
    },
    timeout_secs: Some(30),
};
let env = HashMap::new();
let result = session_dialog::show_selection_dialog(&config, 1000, 1000, &env);
match result {
    SelectionResult::Choice { decision_id: DecisionId(10) } => println!("Allow once"),
    SelectionResult::Choice { decision_id: DecisionId(20) } => println!("Allow for this session"),
    _ => println!("Do not grant access"),
}
```

The deny decision is selected initially. Arrow keys or number keys 1–9 change
selection; Enter returns its `DecisionId`. Escape returns the configured deny
ID regardless of selection. The caller interprets the IDs, not the labels.

For a network picker, use `SelectionKind::NetworkPicker` with these fields:

- `process: String`, `process_path: PathBuf`, `pi_session: String`, `protocol: String`.
- `destination_steps: Box<[DestinationStep; 4]>`, ordered from exact endpoint
  (`<ip>:<port>`) to all ports (`<ip>:*`), local network (`<subnet>:*`), and all
  networks. Each contains `id: DestinationStepId`, `label: String`, and
  `value: String`. Supply the actual scope values and display labels; the
  library does not calculate networks.
- `lifetimes: Vec<LabeledChoice<LifetimeId>>` (for example Once, This Pi session,
  Always), and `default_lifetime: LifetimeId`.

The destination defaults to the first step. Up/Down or Tab change the active row;
Left/Right or 1–9 change the selected option in that row. Enter returns
`SelectionResult::Selected { destination_step_id, lifetime_id }`. Escape returns
`SelectionResult::Denied`. Both kinds retain the countdown and return
`SelectionResult::Timeout` on expiry. The caller must treat timeout as denial.
Duplicate IDs or a missing deny/default ID are invalid before any lock is acquired.

The selection APIs mirror the confirmation APIs:

| Function | Return value |
|---|---|
| `show_selection_dialog(&config, uid, gid, &env)` | `SelectionResult` |
| `spawn_selection_dialog(&config, uid, gid, &env, request_id)` | `io::Result<SelectionProcess>` |
| `show_selection_dialog_inline(config, &env)` | `SelectionResult` |
| `show_selection_dialog_async(config, env)` | `JoinHandle<SelectionResult>` |

`SelectionProcess` supports `wait`, `try_wait` and `cancel`; the same lock
recovery restriction applies as for `DialogProcess`.

### Subprocess wire protocol

Both APIs pass base64 MessagePack configuration in `--config`. Selection kinds
have distinct tags (`Choice` and `NetworkPicker`), so older binaries reject them
rather than presenting a legacy confirmation. Legacy configuration and result
serialization remain unchanged, with exit codes 0 confirmed, 1 denied, 2 timeout,
3 error, and other codes treated as error by legacy parents.

Selection results use codes 1 denied, 2 timeout, 3 error, 4 typed selection,
5 cancelled. Only code 4 carries a MessagePack `SelectionResult::Choice` or
`SelectionResult::Selected` payload on stdout. New selection parents reject
legacy confirmation code 0 and malformed or mismatched typed results. Legacy
parents interpret code 4 or 5 as Error, never confirmation. Stage logs remain
on stderr.

## Cancellable child processes

Use `spawn_dialog` when the caller must cancel a dialog independently of its
completion:

```rust
use session_dialog::{spawn_dialog, DialogResult};

let mut process = spawn_dialog(&config, 1000, 1000, &env, Some("request-42"))?;

loop {
    if let Some(result) = process.try_wait()? {
        break result;
    }
    // Poll or await the caller's cancellation condition here.
}

// On a hard watchdog, after the caller has arranged lock recovery:
let result = process.cancel();
assert_eq!(result, DialogResult::Cancelled);
```

`DialogProcess::wait` blocks and maps exit codes to `DialogResult`. `try_wait`
checks without blocking. `cancel` kills and reaps the child. Dropping a running
`DialogProcess` does not terminate it: a background reaper waits for the child so
its own timeout can release an acquired session lock. Callers must not use
`cancel` for a lock-owning dialog unless they immediately recover any abandoned
lock.

`DialogResult::Cancelled` is also serializable through the existing serde-based
result representation.

## Request correlation and stage logging

`spawn_dialog` accepts an optional request ID. When present, it passes the ID to
the child through `SESSION_DIALOG_REQUEST_ID`, also exported as
`session_dialog::REQUEST_ID_ENV`.

Call `initialize_stage_logging` once to establish the monotonic baseline and
`log_stage("stage-name")` to emit an application-defined stage. The binary
writes request-correlated monotonic timing stages to stderr:

- `binary_start`
- `config_decoded`
- `before_application_run`
- `app_new`
- `ui_return`

Child-process lifecycle stages are logged by the caller around spawn and
completion. Without a request ID, the binary logs `request_id=none`.

## Deployment

`./deploy.sh` builds the locked release binary and installs
`target/release/session-dialog` as `/usr/bin/session-dialog` using `authsudo`.

## License

MIT
