# session-dialog

[![CI](https://github.com/Osso/session-dialog/actions/workflows/ci.yml/badge.svg)](https://github.com/Osso/session-dialog/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Wayland session-lock confirmation dialogs using iced.

## Features

- Session-lock based dialogs (locks screen during confirmation)
- Privilege escalation, network, and generic confirmation prompts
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
