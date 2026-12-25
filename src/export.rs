use crate::{decode, preset::Layout};
use plugins::prelude::{Incoming, Tile};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(4);
const MAX_ATTEMPTS: u8 = 3;

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Wait,
    Variables,
    Open(i32),
    Save,
}

pub(crate) struct Export {
    pub room: i32,
    pub layout: Layout,
    pub paused: Option<String>,
    pub always_skip: bool,
    pub skipped: usize,
    pub encoded: Option<Vec<u8>>,
    floor: Option<Tile>,
    lowest: Option<f32>,
    got_variables: bool,
    hash: Option<i32>,
    sent: Option<Duration>,
    attempts: u8,
    last_error: Option<String>,
}

impl Export {
    pub fn new(room: i32, layout: Layout) -> Self {
        let (x, y) = layout.origin;
        Self {
            room,
            layout,
            paused: None,
            always_skip: false,
            skipped: 0,
            encoded: None,
            floor: Some(Tile { x, y }),
            lowest: None,
            got_variables: false,
            hash: None,
            sent: None,
            attempts: 0,
            last_error: None,
        }
    }

    pub fn status(&self) -> String {
        if self.floor.is_some() {
            return "Reading floor heights...".into();
        }
        if self.layout.next().is_none() {
            return "Finishing copy...".into();
        }
        if !self.got_variables {
            return "Reading room variables...".into();
        }
        format!("Reading {}", self.layout.next().unwrap())
    }

    // Work in small batches to stay under the client's per-event call budget.
    pub fn step(
        &mut self,
        now: Duration,
        mut height: impl FnMut(Tile) -> Option<f32>,
    ) -> Result<Step, String> {
        if self.paused.is_some() {
            return Ok(Step::Wait);
        }
        if self.floor.is_some() {
            for _ in 0..512 {
                let Some(tile) = self.floor else { break };
                if let Some(h) = height(tile).filter(|v| v.is_finite() && *v >= 0.0) {
                    self.lowest = Some(self.lowest.map_or(h, |old| old.min(h)));
                }
                self.floor = if self.lowest == Some(0.0) {
                    None
                } else if tile.y < self.layout.end.1 {
                    Some(Tile {
                        x: tile.x,
                        y: tile.y + 1,
                    })
                } else if tile.x < self.layout.end.0 {
                    Some(Tile {
                        x: tile.x + 1,
                        y: self.layout.origin.1,
                    })
                } else {
                    None
                };
            }
            if self.floor.is_some() {
                return Ok(Step::Wait);
            }
            let Some(z) = self.lowest else {
                self.floor = Some(Tile {
                    x: self.layout.origin.0,
                    y: self.layout.origin.1,
                });
                return Err(
                    "The floor plan is unavailable. Retry once the room has loaded.".into(),
                );
            };
            self.layout.set_base(z);
            return Ok(Step::Wait);
        }
        let Some(next) = self.layout.next() else {
            return Ok(Step::Save);
        };
        if let Some(sent) = self.sent {
            if now.saturating_sub(sent) < TIMEOUT {
                return Ok(Step::Wait);
            }
            if self.attempts >= MAX_ATTEMPTS {
                let what = if self.got_variables {
                    next.to_string()
                } else {
                    "the room variable list".into()
                };
                let why = self.last_error.as_deref().unwrap_or("No matching reply");
                return Err(format!("{why} after {MAX_ATTEMPTS} attempts for {what}."));
            }
        }
        self.sent = Some(now);
        self.attempts += 1;
        if !self.got_variables {
            self.hash = None;
            self.last_error = None;
            self.layout.variables().clear();
            Ok(Step::Variables)
        } else {
            Ok(Step::Open(next.live))
        }
    }

    pub fn skip_summary(&self) -> String {
        let suffix = if self.skipped == 1 { "" } else { "s" };
        format!("{} WIRED configuration{suffix} skipped.", self.skipped)
    }

    pub fn can_skip(&self) -> bool {
        self.paused.is_some()
            && self.got_variables
            && self.sent.is_some()
            && self.layout.next().is_some()
    }

    pub fn skip(&mut self) -> Option<String> {
        if !self.can_skip() {
            return None;
        }
        // Keep the physical box and its preset ID for other selections.
        // Only a matching decoded definition can contribute a settings row.
        let reason = self.paused.take();
        self.layout.completed += 1;
        self.skipped += 1;
        self.retry();
        reason
    }

    pub fn retry(&mut self) {
        self.paused = None;
        self.sent = None;
        self.attempts = 0;
        self.last_error = None;
    }

    /// Return true only for the matching editor window opened by this export.
    /// The client always receives unrelated windows and its variable updates.
    pub fn receive(&mut self, name: Incoming, body: &[u8], now: Duration) -> bool {
        if self.sent.is_none() || self.paused.is_some() {
            return false;
        }
        if !self.got_variables {
            // After a damaged chunk, discard the remainder of this response.
            // Only a new full request can produce a complete variable map.
            if name != Incoming::WiredAllVariablesDiffs || self.last_error.is_some() {
                return false;
            }
            match decode::variable_map(body) {
                Ok(diff) => {
                    if self.hash.is_some_and(|h| h != diff.hash) || !diff.removed.is_empty() {
                        self.last_error = Some("The variable list changed".into());
                        self.sent = Some(now.saturating_sub(TIMEOUT));
                        return false;
                    }
                    self.hash = Some(diff.hash);
                    self.layout.variables().extend(diff.variables);
                    self.sent = Some(now);
                    if diff.is_last_chunk {
                        self.got_variables = true;
                        self.retry();
                    }
                }
                Err(error) => self.last_error = Some(error),
            }
            return false;
        }
        let Some(next) = self.layout.next() else {
            return false;
        };
        if name != next.kind.reply() {
            return false;
        }
        match decode::definition(name, body) {
            Ok(def) if def.id == next.live => match self.layout.add(def) {
                Ok(()) => {
                    self.retry();
                    return true;
                }
                Err(error) => self.last_error = Some(error),
            },
            Err(error) => self.last_error = Some(error),
            _ => {}
        }
        false
    }
}

pub(crate) fn file_name(label: &str, room: i32, existing: &[String]) -> Result<String, String> {
    let mut base = String::new();
    for c in label.trim().trim_end_matches(".json").chars() {
        if base.len() >= 44 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            base.push(c)
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-')
        }
    }
    let mut base = base.trim_end_matches('-').to_string();
    if base.is_empty() {
        base = format!("room-{room}")
    }
    if !plugins::files::is_name(&format!("{base}.json")) {
        base = format!("room-{base}")
    }
    for n in 1..=201 {
        let name = if n == 1 {
            format!("{base}.json")
        } else {
            format!("{base}-{n}.json")
        };
        if !existing.iter().any(|f| f.eq_ignore_ascii_case(&name)) {
            return Ok(name);
        }
    }
    Err("The saves folder is full. Back up files before clearing space.".into())
}
