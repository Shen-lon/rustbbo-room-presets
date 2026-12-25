//! The same class filter applies to individual clicks, stacks and areas.
//! Keep previously picked pieces so editing a name is reversible.
use super::{CYAN, LIMIT, Mode, Mover, Selection};
use plugins::prelude::*;

#[derive(Default)]
pub(super) struct Classes {
    include: String,
    exclude: String,
    pub(super) expanded: bool,
    pub(super) pick: Option<bool>,
}

fn names(input: &str) -> impl Iterator<Item = &str> {
    input
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
}

fn matches(input: &str, code: &str) -> bool {
    names(input).any(|s| match s.strip_suffix('*') {
        Some(prefix) => code
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix)),
        None => s.eq_ignore_ascii_case(code),
    })
}

impl Classes {
    fn allows(&self, code: &str) -> bool {
        (names(&self.include).next().is_none() || matches(&self.include, code))
            && !matches(&self.exclude, code)
    }
    fn active(&self) -> bool {
        names(&self.include).next().is_some() || names(&self.exclude).next().is_some()
    }
}

impl Mover {
    fn refilter(&mut self) {
        let mut next: Selection = self
            .candidates
            .values()
            .filter(|f| self.classes.allows(&f.class.code))
            .take(LIMIT + 1)
            .map(|f| (f.id, f.clone()))
            .collect();
        self.message.clear();
        // Do not silently operate on a truncated selection.
        if next.len() > LIMIT {
            next.clear();
            self.message =
                format!("More than {LIMIT} matches. Narrow the filter or clear the selection.");
        }
        for f in self.selected.values().filter(|f| !next.contains_key(&f.id)) {
            self.paints.remove(&f.id);
            f.clean();
        }
        for &id in next.keys() {
            self.paint(id, Paint::new().show().outline(CYAN));
        }
        self.selected = next;
    }

    pub(super) fn group(&mut self, items: Vec<Furni>) {
        let floor: Vec<_> = items
            .into_iter()
            .filter(|f| f.tile.is_some() && !f.id.on_wall)
            .collect();
        if floor.is_empty() {
            self.message = "No floor furniture here.".into();
            return;
        }
        let mut matching = floor
            .iter()
            .filter(|f| self.classes.allows(&f.class.code))
            .peekable();
        if matching.peek().is_none() {
            self.message = "No furniture here matches your class filter.".into();
            return;
        }
        let added = matching
            .filter(|f| !self.selected.contains_key(&f.id))
            .count();
        if self.selected.len() + added > LIMIT {
            self.message = format!("Select up to {LIMIT} pieces. Try filtering by class.");
            return;
        }
        for f in floor {
            if added == 0 {
                self.candidates.remove(&f.id);
            } else {
                self.candidates.insert(f.id, f);
            }
        }
        self.refilter();
    }

    pub(super) fn picking_class(&self) -> bool {
        self.classes.pick.is_some()
    }

    pub(super) fn pick_class(&mut self, target: &Target) {
        let Some(f) = target
            .furni()
            .filter(|f| !f.id.on_wall && f.tile.is_some() && !f.class.code.is_empty())
        else {
            self.message = "Choose a floor item to read its class name.".into();
            return;
        };
        let list = if self.classes.pick.take() == Some(true) {
            &mut self.classes.include
        } else {
            &mut self.classes.exclude
        };
        if !names(list).any(|s| s.eq_ignore_ascii_case(&f.class.code)) {
            if !list.trim().is_empty() {
                list.push_str(", ");
            }
            list.push_str(&f.class.code);
        }
        self.refilter();
    }

    pub(super) fn filter_view(&mut self, ui: &mut Ui) {
        if self.mode == Mode::Idle {
            return;
        }
        if !self.classes.expanded {
            let label = if self.classes.active() {
                "Edit class filter"
            } else {
                "Filter by class"
            };
            if ui.link(label).clicked() {
                self.classes.expanded = true;
            }
            return;
        }
        ui.title("Class filter");
        ui.text("Separate names with commas. Use wf_* for all WIRED. Exclusions win.")
            .small();
        let include = ui
            .input("Include", &mut self.classes.include)
            .placeholder("All classes")
            .longest(500)
            .changed();
        let exclude = ui
            .input("Exclude", &mut self.classes.exclude)
            .placeholder("None")
            .longest(500)
            .changed();
        if include || exclude {
            self.classes.pick = None;
            self.refilter();
        }
        ui.row(|ui| {
            if self.picking_class() {
                if ui.button("Stop picking").clicked() {
                    self.classes.pick = None;
                }
            } else {
                if ui.button("Pick to include").clicked() {
                    self.classes.pick = Some(true);
                }
                if ui.button("Pick to exclude").clicked() {
                    self.classes.pick = Some(false);
                }
            }
        });
        ui.row(|ui| {
            if self.classes.active() && ui.link("Clear filters").clicked() {
                self.classes = Classes {
                    expanded: true,
                    ..Default::default()
                };
                self.refilter();
            }
            if self.selected.is_empty()
                && !self.candidates.is_empty()
                && ui.link("Clear selection").clicked()
            {
                self.candidates.clear();
                self.message.clear();
            }
            if ui.link("Hide filter").clicked() {
                self.classes.expanded = false;
                self.classes.pick = None;
            }
        });
    }
}
