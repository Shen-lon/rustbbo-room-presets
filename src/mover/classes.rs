//! The same class filter applies to individual clicks, stacks and areas.
//! Keep previously picked pieces so editing a name is reversible.
use super::{CYAN, LIMIT, Mode, Mover, Selection};
use plugins::prelude::*;

#[derive(Default)]
pub(super) struct Classes {
    include: String,
    exclude: String,
    editing: bool,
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

// Class codes, including the *N colour suffix, are what Rustbbo uses to
// render the same miniatures as its furniture list. A prefix has no icon.
fn icons(ui: &mut Ui, input: &mut String) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    let codes: Vec<_> = names(input)
        .filter(|s| seen.insert(s.to_ascii_lowercase()))
        .collect();
    if codes.is_empty() {
        return false;
    }
    let mut remove = None;
    let mut draw = |ui: &mut Ui| {
        ui.row(|ui| {
            for &code in &codes {
                let clicked = ui.id(code, |ui| {
                    let tip = format!("{code} - Click to remove");
                    if code.ends_with('*') {
                        ui.link(code).tip(tip).clicked()
                    } else {
                        ui.furni_icon(code.to_ascii_lowercase()).tip(tip).clicked()
                    }
                });
                if clicked {
                    remove = Some(code);
                }
            }
        });
    };
    if codes.len() > 6 {
        ui.list(90, draw);
    } else {
        draw(ui);
    }
    if let Some(remove) = remove {
        *input = codes
            .iter()
            .copied()
            .filter(|code| !code.eq_ignore_ascii_case(remove))
            .collect::<Vec<_>>()
            .join(", ");
        return true;
    }
    false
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
        let mut changed = false;
        if self.classes.editing {
            changed |= ui
                .input("Include", &mut self.classes.include)
                .placeholder("All classes")
                .longest(500)
                .changed();
            changed |= ui
                .input("Exclude", &mut self.classes.exclude)
                .placeholder("None")
                .longest(500)
                .changed();
        } else {
            ui.grid(2, |ui| {
                for (include, label) in [(true, "Pick to include"), (false, "Pick to exclude")] {
                    ui.id(include, |ui| {
                        ui.column(|ui| {
                            let picking = self.classes.pick == Some(include);
                            if ui
                                .button(if picking { "Stop picking" } else { label })
                                .clicked()
                            {
                                self.classes.pick = (!picking).then_some(include);
                            }
                            let list = if include {
                                &mut self.classes.include
                            } else {
                                &mut self.classes.exclude
                            };
                            changed |= icons(ui, list);
                        })
                    });
                }
            });
        }
        if changed {
            self.classes.pick = None;
            self.refilter();
        }
        ui.row(|ui| {
            if ui
                .link(if self.classes.editing {
                    "Show icons"
                } else {
                    "Edit names"
                })
                .tip("Comma-separated class names or prefixes like wf_*")
                .clicked()
            {
                self.classes.editing = !self.classes.editing;
                self.classes.pick = None;
            }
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
                self.classes.editing = false;
                self.classes.pick = None;
            }
        });
    }
}
