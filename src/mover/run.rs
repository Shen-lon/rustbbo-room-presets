//! One acknowledged room move at a time. Never pick up or recreate a piece.
use super::{
    Selection,
    plan::{Step, footprint},
    terrain::Terrain,
};
use crate::placement::{self, Helper};
use plugins::prelude::*;

pub(super) struct Run {
    pub done: usize,
    pub total: usize,
    pub stop: bool,
    helper: Option<Helper>,
    waiting: Option<Duration>,
    settling: Option<Duration>,
    restoring: bool,
    error: Option<String>,
}

impl Run {
    pub fn new(total: usize, helper: Option<&Furni>) -> Result<Self, String> {
        Ok(Self {
            done: 0,
            total,
            stop: false,
            helper: helper.map(Helper::new).transpose()?,
            waiting: None,
            settling: None,
            restoring: false,
            error: None,
        })
    }

    pub fn status(&self) -> String {
        if self.restoring {
            return "Returning your stack tile...".into();
        }
        if self.stop {
            return "Stopping after the current move...".into();
        }
        format!("{} of {} moved", self.done, self.total)
    }

    pub fn tick(
        &mut self,
        selected: &Selection,
        steps: &[Step],
        terrain: &Terrain,
    ) -> Option<String> {
        let now = Clock.open_for();
        if !self.restoring {
            match self.advance(selected, steps, terrain, now) {
                Ok(false) => return None,
                Ok(true) => {}
                Err(why) => self.error = Some(why),
            }
            self.restoring = true;
        }
        if let Some(h) = &mut self.helper {
            match h.restore(now) {
                Ok(false) => return None,
                Ok(true) => {}
                Err(why) => {
                    h.cancel();
                    let previous = self.error.take().unwrap_or_default();
                    self.error = Some(format!("{previous} Check your stack tile. {why}"));
                }
            }
        }
        let mut message = format!("Moved {} of {}.", self.done, self.total);
        if let Some(why) = &self.error {
            message.push(' ');
            message.push_str(why);
        } else if self.stop && self.done < self.total {
            message.push_str(" Stopped.");
        }
        Some(message)
    }

    fn advance(
        &mut self,
        selected: &Selection,
        steps: &[Step],
        terrain: &Terrain,
        now: Duration,
    ) -> Result<bool, String> {
        let Some(step) = steps.get(self.done) else {
            return Ok(true);
        };
        let before = &selected[&step.id];
        let f = before
            .now()
            .filter(|f| {
                f.id == before.id
                    && f.class.code == before.class.code
                    && f.owner_id == before.owner_id
            })
            .ok_or_else(|| format!("Item {} changed or left the room.", step.id))?;
        if let Some(deadline) = self.waiting {
            if f.tile == Some(step.tile)
                && f.direction == before.direction
                && placement::at_height(f.height, step.height)
            {
                self.waiting = None;
                self.done += 1;
                return Ok(self.stop || self.done == steps.len());
            }
            if now >= deadline
                || f.direction != before.direction
                || (f.tile != before.tile && f.tile != Some(step.tile))
            {
                return Err(format!(
                    "Check item {}. Its move to ({}, {}) at {:.2} wasn't confirmed.",
                    f.id, step.tile.x, step.tile.y, step.height
                ));
            }
            return Ok(false);
        }
        if self.stop {
            return Ok(true);
        }
        if f.tile != before.tile
            || f.direction != before.direction
            || !placement::at_height(f.height, before.height)
            || f.state != before.state
        {
            return Err(format!(
                "Item {} changed since preview. Check it before continuing.",
                f.id
            ));
        }
        let size = placement::dimensions(&f.class, f.direction);
        if let Some(h) = &mut self.helper
            && !h.prepare_for(now, step.tile, step.height, size)?
        {
            return Ok(false);
        }
        // Height updates and object updates can arrive on separate ticks.
        // Do not continue onto a different surface from the one previewed.
        let ready = footprint(&f, step.tile).all(|t| {
            Room.floor_height(t).is_some()
                && (placement::occupies(&f, t)
                    || (terrain.blocked(t) != Some(true)
                        && Room
                            .height(t)
                            .is_some_and(|z| placement::at_height(z, step.height))))
        });
        if !ready {
            if now < *self.settling.get_or_insert(now + Duration::from_secs(2)) {
                return Ok(false);
            }
            return Err(format!(
                "The surface at ({}, {}) changed or is blocked. Check the preview again.",
                step.tile.x, step.tile.y
            ));
        }
        self.settling = None;
        f.move_to(step.tile);
        self.waiting = Some(now + Duration::from_secs(6));
        Ok(false)
    }
}
