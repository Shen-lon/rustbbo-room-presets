//! Shared local preview controls for imports and :heighttest.
use plugins::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Style {
    visible: bool,
    opacity: u8,
    cyan: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 78,
            cyan: true,
        }
    }
}

impl Style {
    pub fn paint(self) -> Option<Paint> {
        if !self.visible || self.opacity == 0 {
            return None;
        }
        let paint = Paint::new().opacity(self.opacity);
        Some(if self.cyan {
            paint.outline(Color::rgb(73, 226, 243))
        } else {
            paint
        })
    }

    pub fn controls(&mut self, ui: &mut Ui) -> bool {
        let before = *self;
        ui.row(|ui| {
            if ui.toggle("Show ghosts", &mut self.visible).changed() && self.visible {
                self.show();
            }
            ui.toggle("Cyan highlight", &mut self.cyan);
        });
        if ui
            .slider("Opacity (%)", &mut self.opacity, 0..=100)
            .changed()
        {
            self.visible = self.opacity != 0;
        }
        *self != before
    }

    pub fn show(&mut self) {
        self.visible = true;
        if self.opacity == 0 {
            self.opacity = Self::default().opacity;
        }
    }

    pub fn changed(mut self, words: &str) -> Result<Self, &'static str> {
        const USAGE: &str = "Use :ghoststyle 60 cyan, 60 plain, on, off or reset.";
        let input = words.to_ascii_lowercase();
        let mut parts = input.split_whitespace();
        match (parts.next(), parts.next(), parts.next()) {
            (Some("on"), None, None) => self.show(),
            (Some("off"), None, None) => self.visible = false,
            (Some("reset"), None, None) => return Ok(Self::default()),
            (Some(number), outline, None) => {
                self.opacity = number
                    .parse::<u8>()
                    .ok()
                    .filter(|n| *n <= 100)
                    .ok_or(USAGE)?;
                self.visible = self.opacity != 0;
                self.cyan = match outline {
                    Some("cyan") => true,
                    Some("plain") => false,
                    None => self.cyan,
                    _ => return Err(USAGE),
                };
            }
            _ => return Err(USAGE),
        }
        Ok(self)
    }

    pub fn description(self) -> String {
        if self.paint().is_none() {
            return "Ghosts hidden. Use :ghoststyle on to show them.".into();
        }
        let outline = if self.cyan {
            "cyan highlight"
        } else {
            "no highlight"
        };
        format!("Ghosts at {}% opacity with {outline}.", self.opacity)
    }
}

/// Rustbbo replaces the whole ghost on change. Keep an unpainted definition
/// so switching to plain or visible also removes the old outline or hide flag.
#[derive(Default)]
pub struct Handles {
    ghosts: Vec<(GhostId, Ghost)>,
    applied: Style,
}

impl Handles {
    pub fn visible(&self) -> bool {
        self.applied.paint().is_some()
    }

    pub fn update(&mut self, ghosts: Vec<Ghost>, style: Style) {
        let paint = style.paint().unwrap_or_else(|| Paint::new().hide());
        while self.ghosts.len() > ghosts.len() {
            if let Some((id, _)) = self.ghosts.pop() {
                id.remove();
            }
        }
        for (i, ghost) in ghosts.into_iter().enumerate() {
            if let Some((id, previous)) = self.ghosts.get_mut(i) {
                if *previous != ghost || self.applied != style {
                    id.change(&ghost.clone().paint(paint));
                    *previous = ghost;
                }
            } else {
                let id = ghost.clone().paint(paint).show();
                self.ghosts.push((id, ghost));
            }
        }
        self.applied = style;
    }

    pub fn repaint(&mut self, style: Style) {
        if self.applied == style {
            return;
        }
        let paint = style.paint().unwrap_or_else(|| Paint::new().hide());
        for (id, ghost) in &self.ghosts {
            id.change(&ghost.clone().paint(paint));
        }
        self.applied = style;
    }

    pub fn remove(self) {
        for (id, _) in self.ghosts {
            id.remove();
        }
    }
}
