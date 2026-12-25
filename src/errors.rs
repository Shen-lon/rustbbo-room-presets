//! A choice made here only affects the current job.
use plugins::prelude::*;

pub enum Action {
    Wait,
    Retry,
    Skip,
}

pub fn controls(
    ui: &mut Ui,
    error: Option<&str>,
    automatic: &mut bool,
    can_retry: bool,
    can_skip: bool,
) -> Action {
    if let Some(reason) = error {
        ui.text(reason);
    }
    let enabled = (error.is_none() || can_skip)
        && ui.toggle("Always skip errors", automatic).changed()
        && *automatic;
    if error.is_none() {
        return Action::Wait;
    }
    let mut action = Action::Wait;
    ui.row(|ui| {
        if can_retry && ui.button("Retry").clicked() {
            action = Action::Retry;
        }
        if can_skip && (ui.button("Skip").clicked() || enabled) {
            action = Action::Skip;
        }
    });
    action
}
