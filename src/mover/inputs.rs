//! Signed group offsets. Preserve partially typed numbers across native
//! redraws, including a minus sign and the decimal point in "1.0".
use super::{Mode, Mover};
use plugins::prelude::*;

fn parse(text: &str, height: bool, max: i32) -> Option<i32> {
    let text = text.trim();
    let value = if height {
        let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
        let (whole, fraction) = digits.split_once(['.', ',']).unwrap_or((digits, ""));
        if (whole.is_empty() && fraction.is_empty())
            || fraction.len() > 2
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let whole = if whole.is_empty() {
            0
        } else {
            whole.parse::<i32>().ok()?
        };
        let cents = match fraction.len() {
            0 => 0,
            1 => 10 * fraction.parse::<i32>().ok()?,
            _ => fraction.parse::<i32>().ok()?,
        };
        let v = whole.checked_mul(100)?.checked_add(cents)?;
        if text.starts_with('-') { -v } else { v }
    } else {
        text.parse().ok()?
    };
    (-max..=max).contains(&value).then_some(value)
}

impl Mover {
    // The SDK reserves keys for focused chat and input fields.
    pub(crate) fn nudge(&mut self, key: Key) -> bool {
        if self.running() || !matches!(self.mode, Mode::Aim | Mode::Adjust | Mode::Axis(..)) {
            return false;
        }
        let (axis, by) = match key {
            Key::Left => (0, -1),
            Key::Right => (0, 1),
            Key::Up => (1, -1),
            Key::Down => (1, 1),
            Key::PageUp if self.offset.stack => (2, 1),
            Key::PageDown if self.offset.stack => (2, -1),
            _ => return false,
        };
        let Some(info) = Room.info() else {
            return false;
        };
        let (value, limit) = match axis {
            0 => (&mut self.offset.x, info.width.max(1)),
            1 => (&mut self.offset.y, info.length.max(1)),
            _ => (&mut self.offset.cm, 8000),
        };
        *value = (*value + by).clamp(-limit, limit);
        self.edits[axis] = None;
        self.mode = Mode::Adjust;
        self.rebuild();
        true
    }

    pub(super) fn offset_fields(&mut self, ui: &mut Ui, info: &RoomInfo) -> bool {
        let mut error = None;
        ui.grid(3, |ui| {
            for (i, (label, max)) in [
                ("X offset", info.width.max(1)),
                ("Y offset", info.length.max(1)),
                ("Z offset", 8000),
            ]
            .into_iter()
            .enumerate()
            {
                let active = i != 2 || self.offset.stack;
                let value = match i {
                    0 => &mut self.offset.x,
                    1 => &mut self.offset.y,
                    _ => &mut self.offset.cm,
                };
                let draft = &mut self.edits[i];
                if !active
                    || draft
                        .as_ref()
                        .is_some_and(|(previous, _)| *previous != *value)
                {
                    *draft = None;
                }
                let mut text = match draft {
                    Some((_, s)) => s.clone(),
                    None if i == 2 => format!("{:.2}", *value as f32 / 100.),
                    None => value.to_string(),
                };
                ui.enabled(active, |ui| {
                    if ui.input(label, &mut text).longest(9).changed() && active {
                        self.mode = Mode::Adjust;
                        if let Some(n) = parse(&text, i == 2, max) {
                            *value = n;
                        }
                        *draft = Some((*value, text));
                    }
                });
                if let Some((_, s)) = draft
                    && parse(s, i == 2, max).is_none()
                {
                    error = Some(if i == 2 {
                        "Z accepts -80 to 80, with up to two decimal places.".into()
                    } else {
                        format!("{label} needs a whole number from -{max} to {max}.")
                    });
                }
            }
        });
        if let Some(msg) = error {
            ui.text(msg).small().color(Color::rgb(157, 35, 37));
            return false;
        }
        true
    }
}
