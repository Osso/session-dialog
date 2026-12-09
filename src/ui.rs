//! Iced session-lock dialog UI

use crate::selection::{PickerRow, PromptKey, SelectionState};
use crate::{
    log_stage, DialogConfig, DialogResult, SelectionConfig, SelectionKind, SelectionResult,
};
use iced::border::Radius;
use iced::font::Weight;
use iced::keyboard::{self, Key};
use iced::widget::{column, container, row, text, Space};
use iced::window::Id;
use iced::{Alignment, Color, Element, Event, Font, Length, Subscription, Task};
use iced_sessionlock::actions::UnLockAction;
use iced_sessionlock::application;
use std::sync::{Arc, Mutex};
use std::time::Instant;

// Ayu Dark palette
const SCRIM: Color = Color::from_rgb8(0x05, 0x08, 0x0D);
const CARD_BG: Color = Color::from_rgb8(0x0F, 0x13, 0x1A);
const CARD_BORDER: Color = Color::from_rgb8(0x1C, 0x22, 0x2C);
const INSET_BG: Color = Color::from_rgb8(0x0A, 0x0D, 0x12);
const KEYCAP_BG: Color = Color::from_rgb8(0x1A, 0x20, 0x2A);
const KEYCAP_BORDER: Color = Color::from_rgb8(0x2B, 0x33, 0x40);
const TEXT_PRIMARY: Color = Color::from_rgb8(0xE6, 0xE1, 0xCF);
const TEXT_BODY: Color = Color::from_rgb8(0xBF, 0xBD, 0xB6);
const TEXT_MUTED: Color = Color::from_rgb8(0x8A, 0x91, 0x99);
const ACCENT: Color = Color::from_rgb8(0xE6, 0xB4, 0x50);
const SUCCESS: Color = Color::from_rgb8(0xAA, 0xD9, 0x4C);
const DANGER: Color = Color::from_rgb8(0xD9, 0x57, 0x57);

const CARD_WIDTH: f32 = 700.0;

/// Run a legacy confirmation dialog.
pub fn run(config: DialogConfig) -> DialogResult {
    match run_prompt(Prompt::Legacy(config)) {
        Some(Outcome::Legacy(result)) => result,
        _ => DialogResult::Error,
    }
}

/// Run a typed selection dialog after validating its configuration.
pub fn run_selection(config: SelectionConfig) -> SelectionResult {
    let state = match SelectionState::new(config) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("session-dialog: invalid selection config: {error}");
            return SelectionResult::Error;
        }
    };
    match run_prompt(Prompt::Selection(state)) {
        Some(Outcome::Selection(result)) => result,
        _ => SelectionResult::Error,
    }
}

#[derive(Clone)]
enum Prompt {
    Legacy(DialogConfig),
    Selection(SelectionState),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Legacy(DialogResult),
    Selection(SelectionResult),
}

impl Prompt {
    fn timeout_secs(&self) -> Option<u32> {
        match self {
            Self::Legacy(config) => config.timeout_secs,
            Self::Selection(state) => state.config.timeout_secs,
        }
    }

    fn timeout(&self) -> Outcome {
        match self {
            Self::Legacy(_) => Outcome::Legacy(DialogResult::Timeout),
            Self::Selection(_) => Outcome::Selection(SelectionResult::Timeout),
        }
    }

    fn press(&mut self, key: PromptKey) -> Option<Outcome> {
        match self {
            Self::Legacy(_) => match key {
                PromptKey::Enter => Some(Outcome::Legacy(DialogResult::Confirmed)),
                PromptKey::Escape => Some(Outcome::Legacy(DialogResult::Denied)),
                _ => None,
            },
            Self::Selection(state) => state.press(key).map(Outcome::Selection),
        }
    }

    fn respond(&mut self, key: Option<PromptKey>, elapsed_secs: u64) -> Option<Outcome> {
        let expired = self
            .timeout_secs()
            .is_some_and(|timeout| elapsed_secs >= u64::from(timeout));
        if expired {
            return Some(self.timeout());
        }
        key.and_then(|key| self.press(key))
    }

    fn content(&self) -> Element<'_, Message> {
        match self {
            Self::Legacy(config) => column![
                header(config.title(), config.subtitle()),
                command_block(&config.detail()),
            ]
            .spacing(22)
            .into(),
            Self::Selection(state) => selection_content(state),
        }
    }
}

fn run_prompt(mut prompt: Prompt) -> Option<Outcome> {
    let default = prompt.press(PromptKey::Escape);
    let outcome = Arc::new(Mutex::new(default));
    let app_outcome = Arc::clone(&outcome);
    log_stage("before_application_run");
    let boot = move || App::new(prompt.clone(), Arc::clone(&app_outcome));
    let result = application(boot, App::update, App::view)
        .subscription(App::subscription)
        .run();
    log_stage("ui_return");
    result.ok()?;
    let selected = *outcome.lock().unwrap();
    selected
}

struct App {
    start_time: Instant,
    prompt: Prompt,
    outcome: Arc<Mutex<Option<Outcome>>>,
    finished: bool,
}

#[derive(Debug, Clone)]
enum Message {
    Event(Event),
    Tick,
    UnLock,
}

impl TryInto<UnLockAction> for Message {
    type Error = Self;
    fn try_into(self) -> Result<UnLockAction, Self::Error> {
        if let Self::UnLock = self {
            return Ok(UnLockAction);
        }
        Err(self)
    }
}

impl App {
    fn new(prompt: Prompt, outcome: Arc<Mutex<Option<Outcome>>>) -> Self {
        log_stage("app_new");
        Self {
            start_time: Instant::now(),
            prompt,
            outcome,
            finished: false,
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = iced::event::listen().map(Message::Event);
        if self.prompt.timeout_secs().is_some() {
            let tick = iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Tick);
            return Subscription::batch([events, tick]);
        }
        events
    }

    fn finish(&mut self, outcome: Outcome) -> Task<Message> {
        *self.outcome.lock().unwrap() = Some(outcome);
        self.finished = true;
        Task::done(Message::UnLock)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if self.finished {
            return Task::none();
        }
        let key = match message {
            Message::Event(Event::Keyboard(keyboard::Event::KeyPressed { key, .. })) => {
                prompt_key(&key)
            }
            _ => None,
        };
        let elapsed = self.start_time.elapsed().as_secs();
        match self.prompt.respond(key, elapsed) {
            Some(outcome) => self.finish(outcome),
            None => Task::none(),
        }
    }

    fn view(&self, _id: Id) -> Element<'_, Message> {
        let elapsed_secs = self.start_time.elapsed().as_secs() as u32;
        let enter_label = match &self.prompt {
            Prompt::Legacy(_) => "Allow",
            Prompt::Selection(_) => "Select",
        };
        let card = container(
            column![
                self.prompt.content(),
                divider(),
                footer(self.prompt.timeout_secs(), elapsed_secs, enter_label),
            ]
            .spacing(22),
        )
        .width(Length::Fixed(CARD_WIDTH))
        .padding(32)
        .style(card_style);

        container(card)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(|_theme| container::Style {
                background: Some(SCRIM.into()),
                ..Default::default()
            })
            .into()
    }
}

fn prompt_key(key: &Key) -> Option<PromptKey> {
    use keyboard::key::Named;
    match key {
        Key::Named(Named::Enter) => Some(PromptKey::Enter),
        Key::Named(Named::Escape) => Some(PromptKey::Escape),
        Key::Named(Named::ArrowLeft) => Some(PromptKey::Left),
        Key::Named(Named::ArrowRight) => Some(PromptKey::Right),
        Key::Named(Named::ArrowUp) => Some(PromptKey::Up),
        Key::Named(Named::ArrowDown) => Some(PromptKey::Down),
        Key::Named(Named::Tab) => Some(PromptKey::Tab),
        Key::Character(value) if value.len() == 1 => value.parse().ok().map(PromptKey::Number),
        _ => None,
    }
}

fn selection_content(state: &SelectionState) -> Element<'_, Message> {
    match &state.config.kind {
        SelectionKind::Choice {
            title,
            message,
            detail,
            decisions,
            ..
        } => choice_content(title, message, detail, decisions, state.decision),
        SelectionKind::NetworkPicker {
            process,
            process_path,
            pi_session,
            protocol,
            destination_steps,
            lifetimes,
            ..
        } => {
            let context = format!(
                "{process} ({protocol})\n{}\nPi session: {pi_session}",
                process_path.display()
            );
            picker_content(&context, state, destination_steps, lifetimes)
        }
    }
}

fn choice_content<'a>(
    title: &str,
    message: &str,
    detail: &str,
    decisions: &[crate::LabeledChoice<crate::DecisionId>],
    selected: usize,
) -> Element<'a, Message> {
    let options = decisions.iter().enumerate().map(|(index, choice)| {
        let label = format!("{}. {}", index + 1, choice.label);
        selection_line(&label, index == selected)
    });
    column![
        header(title, message),
        command_block(detail),
        iced::widget::Column::with_children(options).spacing(4),
        text("↑ / ↓ or 1–9: choose a decision")
            .size(16)
            .color(TEXT_MUTED),
    ]
    .spacing(16)
    .into()
}

fn picker_content<'a>(
    context: &str,
    state: &SelectionState,
    destination_steps: &[crate::DestinationStep; 4],
    lifetimes: &[crate::LabeledChoice<crate::LifetimeId>],
) -> Element<'a, Message> {
    let destination = &destination_steps[state.destination];
    let scope = format!(
        "Destination: {} — {} ({}/{})",
        destination.label,
        destination.value,
        state.destination + 1,
        destination_steps.len()
    );
    let lifetime = format!(
        "Lifetime: {} ({}/{})",
        lifetimes[state.lifetime].label,
        state.lifetime + 1,
        lifetimes.len()
    );
    column![
        header(
            "Network Connection Request",
            "An application wants to connect to:"
        ),
        command_block(context),
        selection_line(&scope, state.row == PickerRow::Destination),
        selection_line(&lifetime, state.row == PickerRow::Lifetime),
        text("↑ / ↓ or Tab: change row   ← / → or 1–9: change option")
            .size(16)
            .color(TEXT_MUTED),
    ]
    .spacing(12)
    .into()
}

fn selection_line<'a>(label: &str, selected: bool) -> Element<'a, Message> {
    let marker = if selected { "›" } else { " " };
    let color = if selected { ACCENT } else { TEXT_BODY };
    container(
        row![
            text(marker).color(color).size(20),
            text(label.to_owned())
                .color(color)
                .size(18)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_theme| container::Style {
        background: Some(INSET_BG.into()),
        border: iced::Border {
            color: if selected { ACCENT } else { CARD_BORDER },
            width: 1.0,
            radius: Radius::from(5.0),
        },
        ..Default::default()
    })
    .into()
}

fn header<'a>(title: &str, subtitle: &str) -> Element<'a, Message> {
    column![
        text(title.to_string())
            .size(30)
            .font(Font {
                weight: Weight::Bold,
                ..Font::DEFAULT
            })
            .color(TEXT_PRIMARY),
        text(subtitle.to_string()).size(18).color(TEXT_BODY),
    ]
    .spacing(8)
    .into()
}

fn command_block<'a>(detail: &str) -> Element<'a, Message> {
    container(
        text(detail.to_string())
            .size(19)
            .font(Font::MONOSPACE)
            .color(ACCENT)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .width(Length::Fill)
    .padding([16, 18])
    .style(|_theme| container::Style {
        background: Some(INSET_BG.into()),
        border: iced::Border {
            color: CARD_BORDER,
            width: 1.0,
            radius: Radius::from(8.0),
        },
        ..Default::default()
    })
    .into()
}

fn divider<'a>() -> Element<'a, Message> {
    container(Space::new().width(Length::Fill).height(1))
        .style(|_theme| container::Style {
            background: Some(CARD_BORDER.into()),
            ..Default::default()
        })
        .into()
}

fn footer<'a>(
    timeout_secs: Option<u32>,
    elapsed_secs: u32,
    enter_label: &'static str,
) -> Element<'a, Message> {
    let mut footer = row![
        keycap("Enter"),
        text(enter_label).size(17).color(SUCCESS),
        Space::new().width(16),
        keycap("Esc"),
        text("Deny").size(17).color(DANGER),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(timeout) = timeout_secs {
        let remaining = timeout.saturating_sub(elapsed_secs);
        let color = if remaining <= 5 { DANGER } else { TEXT_MUTED };
        footer = footer.push(Space::new().width(Length::Fill)).push(
            text(format!("Auto-deny in {}s", remaining))
                .size(16)
                .font(Font::MONOSPACE)
                .color(color),
        );
    }

    footer.into()
}

fn keycap<'a>(label: &'static str) -> Element<'a, Message> {
    container(text(label).size(15).font(Font::MONOSPACE).color(TEXT_BODY))
        .padding([4, 10])
        .style(|_theme| container::Style {
            background: Some(KEYCAP_BG.into()),
            border: iced::Border {
                color: KEYCAP_BORDER,
                width: 1.0,
                radius: Radius::from(5.0),
            },
            ..Default::default()
        })
        .into()
}

fn card_style(_theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(CARD_BG.into()),
        border: iced::Border {
            color: CARD_BORDER,
            width: 1.0,
            radius: Radius::from(12.0),
        },
        shadow: iced::Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.45),
            offset: iced::Vector::new(0.0, 12.0),
            blur_radius: 48.0,
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{choice_config, picker_config};
    use crate::{DecisionId, DestinationStepId, LifetimeId};

    #[test]
    fn selection_timeout_takes_precedence_over_enter() {
        for config in [choice_config(), picker_config()] {
            let timeout = u64::from(config.timeout_secs.unwrap());
            let mut prompt = Prompt::Selection(SelectionState::new(config).unwrap());
            assert_eq!(prompt.respond(None, timeout - 1), None);
            assert_eq!(
                prompt.respond(None, timeout),
                Some(Outcome::Selection(SelectionResult::Timeout))
            );
            assert_eq!(
                prompt.respond(Some(PromptKey::Enter), timeout),
                Some(Outcome::Selection(SelectionResult::Timeout))
            );
        }
    }

    #[test]
    fn actual_keyboard_keys_map_to_selection_actions() {
        use keyboard::key::Named;
        let mut choice = Prompt::Selection(SelectionState::new(choice_config()).unwrap());
        assert_eq!(
            choice.respond(prompt_key(&Key::Character("2".into())), 1),
            None
        );
        assert_eq!(
            choice.respond(prompt_key(&Key::Named(Named::Enter)), 1),
            Some(Outcome::Selection(SelectionResult::Choice {
                decision_id: DecisionId(42)
            }))
        );
        let mut picker = Prompt::Selection(SelectionState::new(picker_config()).unwrap());
        assert_eq!(
            picker.respond(prompt_key(&Key::Named(Named::ArrowRight)), 1),
            None
        );
        assert_eq!(picker.respond(prompt_key(&Key::Named(Named::Tab)), 1), None);
        assert_eq!(
            picker.respond(prompt_key(&Key::Named(Named::ArrowLeft)), 1),
            None
        );
        assert_eq!(
            picker.respond(prompt_key(&Key::Named(Named::Enter)), 1),
            Some(Outcome::Selection(SelectionResult::Selected {
                destination_step_id: DestinationStepId(25),
                lifetime_id: LifetimeId(3)
            }))
        );
    }
}
