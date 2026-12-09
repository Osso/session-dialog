//! Typed selection prompts and their display-independent keyboard state.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::Hash;
use std::path::PathBuf;

/// Identifier supplied by the caller, independent of the displayed decision label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DecisionId(pub u32);

/// Identifier supplied by the caller for a destination scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DestinationStepId(pub u32);

/// Identifier supplied by the caller for a grant lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LifetimeId(pub u32);

/// An option with a caller-supplied ID and display label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabeledChoice<Id> {
    pub id: Id,
    pub label: String,
}

/// A network scope and its concrete, caller-supplied display value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DestinationStep {
    pub id: DestinationStepId,
    pub label: String,
    pub value: String,
}

/// Outcome of a typed selection prompt. No selection is a generic confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionResult {
    Choice {
        decision_id: DecisionId,
    },
    Selected {
        destination_step_id: DestinationStepId,
        lifetime_id: LifetimeId,
    },
    Denied,
    Timeout,
    Error,
    Cancelled,
}

/// Selection prompt kinds, separate from the legacy confirmation API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionKind {
    Choice {
        title: String,
        message: String,
        detail: String,
        decisions: Vec<LabeledChoice<DecisionId>>,
        deny: DecisionId,
    },
    NetworkPicker {
        process: String,
        process_path: PathBuf,
        pi_session: String,
        protocol: String,
        /// Ordered from exact endpoint to all ports, local network, all networks.
        /// The first step is selected initially.
        destination_steps: Box<[DestinationStep; 4]>,
        lifetimes: Vec<LabeledChoice<LifetimeId>>,
        default_lifetime: LifetimeId,
    },
}

/// Configuration for the typed selection APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionConfig {
    pub kind: SelectionKind,
    pub timeout_secs: Option<u32>,
}

impl SelectionConfig {
    pub fn to_bytes(&self) -> Vec<u8> {
        rmp_serde::to_vec(self).expect("serialize selection config")
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, rmp_serde::decode::Error> {
        rmp_serde::from_slice(bytes)
    }

    /// Validate IDs and defaults before a prompt can acquire the session lock.
    pub fn validate(&self) -> Result<(), &'static str> {
        match &self.kind {
            SelectionKind::Choice {
                decisions, deny, ..
            } => validate_choices(decisions, *deny),
            SelectionKind::NetworkPicker {
                destination_steps,
                lifetimes,
                default_lifetime,
                ..
            } => {
                if !unique_ids(destination_steps.iter().map(|step| step.id)) {
                    return Err("duplicate destination step ID");
                }
                validate_choices(lifetimes, *default_lifetime)
            }
        }
    }

    /// Check whether a positive result refers to options in this prompt.
    pub(crate) fn accepts(&self, result: SelectionResult) -> bool {
        match (&self.kind, result) {
            (SelectionKind::Choice { decisions, .. }, SelectionResult::Choice { decision_id }) => {
                decisions.iter().any(|choice| choice.id == decision_id)
            }
            (
                SelectionKind::NetworkPicker {
                    destination_steps,
                    lifetimes,
                    ..
                },
                SelectionResult::Selected {
                    destination_step_id,
                    lifetime_id,
                },
            ) => {
                let valid_destination = destination_steps
                    .iter()
                    .any(|step| step.id == destination_step_id);
                valid_destination && lifetimes.iter().any(|choice| choice.id == lifetime_id)
            }
            _ => false,
        }
    }
}

fn unique_ids<Id: Eq + Hash>(mut ids: impl Iterator<Item = Id>) -> bool {
    let mut seen = HashSet::new();
    ids.all(|id| seen.insert(id))
}

fn validate_choices<Id: Copy + Eq + Hash>(
    choices: &[LabeledChoice<Id>],
    default: Id,
) -> Result<(), &'static str> {
    if !unique_ids(choices.iter().map(|choice| choice.id)) {
        return Err("duplicate choice ID");
    }
    if !choices.iter().any(|choice| choice.id == default) {
        return Err("default choice ID not in options");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PromptKey {
    Enter,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Tab,
    Number(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerRow {
    Destination,
    Lifetime,
}

#[derive(Debug, Clone)]
pub(crate) struct SelectionState {
    pub config: SelectionConfig,
    pub decision: usize,
    pub destination: usize,
    pub lifetime: usize,
    pub row: PickerRow,
}

impl SelectionState {
    pub fn new(config: SelectionConfig) -> Result<Self, &'static str> {
        config.validate()?;
        let mut state = Self {
            config,
            decision: 0,
            destination: 0,
            lifetime: 0,
            row: PickerRow::Destination,
        };
        match &state.config.kind {
            SelectionKind::Choice {
                decisions, deny, ..
            } => {
                state.decision = decisions
                    .iter()
                    .position(|choice| choice.id == *deny)
                    .unwrap();
            }
            SelectionKind::NetworkPicker {
                lifetimes,
                default_lifetime,
                ..
            } => {
                state.lifetime = lifetimes
                    .iter()
                    .position(|choice| choice.id == *default_lifetime)
                    .unwrap();
            }
        }
        Ok(state)
    }

    pub fn press(&mut self, key: PromptKey) -> Option<SelectionResult> {
        match &self.config.kind {
            SelectionKind::Choice {
                decisions, deny, ..
            } => match key {
                PromptKey::Enter => {
                    return Some(SelectionResult::Choice {
                        decision_id: decisions[self.decision].id,
                    })
                }
                PromptKey::Escape => return Some(SelectionResult::Choice { decision_id: *deny }),
                _ => self.decision = move_index(self.decision, decisions.len(), key, true),
            },
            SelectionKind::NetworkPicker {
                destination_steps,
                lifetimes,
                ..
            } => match key {
                PromptKey::Enter => {
                    return Some(SelectionResult::Selected {
                        destination_step_id: destination_steps[self.destination].id,
                        lifetime_id: lifetimes[self.lifetime].id,
                    })
                }
                PromptKey::Escape => return Some(SelectionResult::Denied),
                _ => self.move_picker(key, destination_steps.len(), lifetimes.len()),
            },
        }
        None
    }

    fn move_picker(&mut self, key: PromptKey, destinations: usize, lifetimes: usize) {
        match key {
            PromptKey::Up => self.row = PickerRow::Destination,
            PromptKey::Down => self.row = PickerRow::Lifetime,
            PromptKey::Tab => {
                self.row = match self.row {
                    PickerRow::Destination => PickerRow::Lifetime,
                    PickerRow::Lifetime => PickerRow::Destination,
                }
            }
            _ => match self.row {
                PickerRow::Destination => {
                    self.destination = move_index(self.destination, destinations, key, false)
                }
                PickerRow::Lifetime => {
                    self.lifetime = move_index(self.lifetime, lifetimes, key, false)
                }
            },
        }
    }
}

fn move_index(index: usize, len: usize, key: PromptKey, vertical: bool) -> usize {
    match key {
        PromptKey::Left => index.saturating_sub(1),
        PromptKey::Right => (index + 1).min(len - 1),
        PromptKey::Up if vertical => index.saturating_sub(1),
        PromptKey::Down if vertical => (index + 1).min(len - 1),
        PromptKey::Number(number) if (1..=len).contains(&number) => number - 1,
        _ => index,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn choice_config() -> SelectionConfig {
        SelectionConfig {
            kind: SelectionKind::Choice {
                title: "Grant access".into(),
                message: "An application requests access".into(),
                detail: "read my-file".into(),
                decisions: vec![
                    LabeledChoice {
                        id: DecisionId(8),
                        label: "Allow once".into(),
                    },
                    LabeledChoice {
                        id: DecisionId(42),
                        label: "Allow for this Pi session".into(),
                    },
                    LabeledChoice {
                        id: DecisionId(99),
                        label: "Deny".into(),
                    },
                ],
                deny: DecisionId(99),
            },
            timeout_secs: Some(30),
        }
    }

    fn destination_steps() -> [DestinationStep; 4] {
        [
            DestinationStep {
                id: DestinationStepId(10),
                label: "Exact endpoint".into(),
                value: "192.0.2.9:443".into(),
            },
            DestinationStep {
                id: DestinationStepId(25),
                label: "All ports".into(),
                value: "192.0.2.9:*".into(),
            },
            DestinationStep {
                id: DestinationStepId(30),
                label: "Local network".into(),
                value: "192.0.2.0/24:*".into(),
            },
            DestinationStep {
                id: DestinationStepId(41),
                label: "All networks".into(),
                value: "*:*".into(),
            },
        ]
    }

    pub fn picker_config() -> SelectionConfig {
        SelectionConfig {
            kind: SelectionKind::NetworkPicker {
                process: "curl".into(),
                process_path: "/usr/bin/curl".into(),
                pi_session: "pi-session-42".into(),
                protocol: "TCP".into(),
                destination_steps: Box::new(destination_steps()),
                lifetimes: vec![
                    LabeledChoice {
                        id: LifetimeId(3),
                        label: "Once".into(),
                    },
                    LabeledChoice {
                        id: LifetimeId(7),
                        label: "This Pi session".into(),
                    },
                    LabeledChoice {
                        id: LifetimeId(9),
                        label: "Always".into(),
                    },
                ],
                default_lifetime: LifetimeId(7),
            },
            timeout_secs: Some(20),
        }
    }

    #[test]
    fn choice_keys_select_ids_and_escape_denies() {
        let mut state = SelectionState::new(choice_config()).unwrap();
        assert_eq!(
            state.press(PromptKey::Enter),
            Some(SelectionResult::Choice {
                decision_id: DecisionId(99)
            })
        );
        assert_eq!(state.press(PromptKey::Up), None);
        assert_eq!(
            state.press(PromptKey::Enter),
            Some(SelectionResult::Choice {
                decision_id: DecisionId(42)
            })
        );
        assert_eq!(state.press(PromptKey::Number(1)), None);
        assert_eq!(state.press(PromptKey::Left), None);
        assert_eq!(state.press(PromptKey::Number(9)), None);
        assert_eq!(
            state.press(PromptKey::Enter),
            Some(SelectionResult::Choice {
                decision_id: DecisionId(8)
            })
        );
        assert_eq!(
            state.press(PromptKey::Escape),
            Some(SelectionResult::Choice {
                decision_id: DecisionId(99)
            })
        );
    }

    #[test]
    fn picker_navigation_preserves_independent_rows_and_defaults() {
        let mut state = SelectionState::new(picker_config()).unwrap();
        assert_eq!(
            state.press(PromptKey::Enter),
            Some(SelectionResult::Selected {
                destination_step_id: DestinationStepId(10),
                lifetime_id: LifetimeId(7)
            })
        );
        for expected in [25, 30, 41, 41] {
            assert_eq!(state.press(PromptKey::Right), None);
            assert_eq!(
                state.press(PromptKey::Enter),
                Some(SelectionResult::Selected {
                    destination_step_id: DestinationStepId(expected),
                    lifetime_id: LifetimeId(7)
                })
            );
        }
        state.press(PromptKey::Down);
        state.press(PromptKey::Number(3));
        state.press(PromptKey::Tab);
        state.press(PromptKey::Left);
        assert_eq!(
            state.press(PromptKey::Enter),
            Some(SelectionResult::Selected {
                destination_step_id: DestinationStepId(30),
                lifetime_id: LifetimeId(9)
            })
        );
        assert_eq!(
            state.press(PromptKey::Escape),
            Some(SelectionResult::Denied)
        );
    }

    #[test]
    fn selection_configs_round_trip_through_msgpack() {
        for config in [choice_config(), picker_config()] {
            assert_eq!(
                SelectionConfig::from_bytes(&config.to_bytes()).unwrap(),
                config
            );
            assert!(crate::DialogConfig::from_bytes(&config.to_bytes()).is_err());
        }
    }

    #[test]
    fn invalid_choice_and_picker_defaults_are_rejected() {
        let mut config = choice_config();
        if let SelectionKind::Choice { deny, .. } = &mut config.kind {
            *deny = DecisionId(0);
        }
        assert!(SelectionState::new(config).is_err());
        let mut config = picker_config();
        if let SelectionKind::NetworkPicker { lifetimes, .. } = &mut config.kind {
            lifetimes.clear();
        }
        assert!(SelectionState::new(config).is_err());
    }
}
