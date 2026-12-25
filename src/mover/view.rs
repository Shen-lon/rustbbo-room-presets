use super::*;
const AXES: [&str; 3] = ["X", "Y", "Z"];
const INK: Color = Color::rgb(15, 42, 55);
const WARNING: Color = Color::rgb(157, 35, 37);
const SOURCE: Color = Color::rgb(183, 132, 255);
const DESTINATION: Color = Color::rgb(255, 224, 85);

fn label(f: &Furni) -> &str {
    if f.class.name.is_empty() {
        &f.class.code
    } else {
        &f.class.name
    }
}

impl Mover {
    pub fn edit_selection(&mut self, filters: bool) {
        self.quick = false;
        self.edits = Default::default();
        self.mode = Mode::Items;
        self.clear_visuals();
        self.plan = Plan::default();
        self.helper = None;
        self.offset = Offset::default();
        self.classes.pick = None;
        self.classes.expanded |= filters;
        self.render();
        self.message.clear();
    }

    fn draw_positions(&self, over: &mut Overlay) {
        // Reserve every source anchor and every destination without a
        // ghost first, then fill the rest of the rotated footprints.
        let mut tiles = BTreeMap::new();
        for f in self.selected.values() {
            tiles.insert(f.tile.unwrap(), (SOURCE, 46));
        }
        for step in self.plan.moves.iter().skip(GHOSTS) {
            tiles.insert(step.tile, (DESTINATION, 68));
        }
        for &id in self.plan.blocked.keys() {
            tiles.insert(self.selected[&id].tile.unwrap(), (RED, 42));
        }
        for step in self.plan.moves.iter().skip(GHOSTS) {
            for tile in plan::footprint(&self.selected[&step.id], step.tile) {
                if tiles.len() >= 400 {
                    break;
                }
                tiles.entry(tile).or_insert((DESTINATION, 68));
            }
        }
        for f in self.selected.values() {
            for tile in plan::footprint(f, f.tile.unwrap()) {
                if tiles.len() >= 400 {
                    break;
                }
                tiles.entry(tile).or_insert((SOURCE, 46));
            }
        }
        for (tile, (colour, opacity)) in tiles {
            over.tile(tile).paint(colour).opacity(opacity);
        }
    }

    pub fn draw(&self, over: &mut Overlay) {
        if !self.capturing() {
            return;
        }
        if let Mode::Area(Some(start)) = self.mode {
            let t = Pointer.tile().unwrap_or(start);
            Area::between(start, t).draw(over);
            over.tile(start).text("1").background(INK);
        }
        self.draw_positions(over);
        // While following the pointer the buttons would move away from
        // every click. Show them once the user pins the preview.
        if matches!(self.mode, Mode::Adjust | Mode::Axis(..)) {
            self.draw_axes(over);
        }
    }

    pub fn view(&mut self, ui: &mut Ui) {
        self.seen = Some(Clock.open_for());
        if let Some(run) = &mut self.run {
            ui.title("Moving furniture");
            ui.progress(run.status(), run.done as f32 / run.total.max(1) as f32);
            ui.text("Completed moves stay in the room.").small();
            if !run.stop && ui.button("Stop moving").clicked() {
                run.stop = true;
            }
            return;
        }
        let Some(info) = Room.info().filter(RoomInfo::can_build) else {
            self.reset();
            ui.text("Enter a room where you can move furniture.");
            return;
        };
        if self.room.is_some_and(|id| id != info.id) {
            self.reset();
        }
        if self.mode == Mode::Idle && self.message.is_empty() {
            self.mode = Mode::Items;
        }
        self.room = Some(info.id);
        if self.mode.preview() {
            self.adjust(ui, &info);
        } else {
            self.select(ui);
        }
        if !self.message.is_empty() {
            ui.text(&self.message).small();
        }
    }

    fn select(&mut self, ui: &mut Ui) {
        if self.quick {
            ui.title("Quick move");
            ui.text(match self.mode {
                Mode::Area(None) => "Click the first corner.",
                Mode::Area(Some(_)) => "Click the opposite corner.",
                Mode::Stack => "Click the stack to move.",
                _ => "Click the item to move.",
            })
            .bold()
            .color(INK);
            ui.text("Click a destination to pin the preview.").small();
            ui.row(|ui| {
                if ui.button("Select a group").clicked() {
                    self.edit_selection(false);
                }
                if ui.link("Cancel move").clicked() {
                    self.cancel();
                }
            });
            return;
        }
        ui.title("Move furniture");
        ui.grid(3, |ui| {
            for (label, mode) in [
                ("Items", Mode::Items),
                ("Stack", Mode::Stack),
                ("Area", Mode::Area(None)),
            ] {
                if ui.button(label).clicked() {
                    self.classes.pick = None;
                    self.mode = mode;
                    self.message.clear();
                }
            }
        });
        ui.text(if self.picking_class() {
            "Click furniture in the room to copy its class name."
        } else {
            match self.mode {
                Mode::Stack => "Click a tile to select the entire stack.",
                Mode::Area(None) => "Click the first corner of the area.",
                Mode::Area(Some(_)) => "Now click the opposite corner.",
                Mode::Items if !self.selected.is_empty() => {
                    "Pick more items or click a floor tile to preview the move."
                }
                Mode::Items => "Click furniture to add or remove it from the group.",
                _ => "Choose Items, Stack or Area to begin.",
            }
        })
        .small();
        ui.separator();
        let n = self.selected.len();
        if n == 0 {
            ui.text("Nothing selected").bold();
            ui.text(format!("You can combine selections, up to {LIMIT} pieces."))
                .small();
        } else {
            ui.text(format!("{} selected", crate::count(n, "item")))
                .bold();
            let f = self.selected.values().next().unwrap();
            if n == 1 {
                let t = f.tile.unwrap();
                let name = label(f);
                ui.text(format!(
                    "{name} at ({}, {}), height {:.2}",
                    t.x, t.y, f.height
                ))
                .small();
            }
            ui.row(|ui| {
                if ui.button("Adjust position").clicked() {
                    self.aim();
                }
                if ui.link("Clear selection").clicked() {
                    let filters = std::mem::take(&mut self.classes);
                    self.reset();
                    self.classes = filters;
                    self.classes.pick = None;
                    self.message.clear();
                }
            });
        }
        self.filter_view(ui);
        if self.mode != Mode::Idle && ui.link("Cancel move").clicked() {
            self.cancel();
        }
    }

    fn adjust(&mut self, ui: &mut Ui, info: &RoomInfo) {
        ui.title(format!(
            "Move {}",
            crate::count(self.selected.len(), "item")
        ));
        let before = self.offset;
        ui.row(|ui| {
            ui.toggle("Use stacker", &mut self.offset.stack);
            ui.toggle("Flatten", &mut self.offset.flat);
        });
        if self.offset.stack {
            if !before.stack {
                self.auto_helper();
            }
            ui.row(|ui| {
                if ui.link("Pick stack tile").clicked() {
                    self.mode = Mode::Helper;
                }
                if let Some(h) = &self.helper {
                    let t = h.tile.unwrap();
                    let (x, y) = placement::stack_size(&h.class.code).unwrap();
                    ui.text(format!("{x} × {y} at ({}, {})", t.x, t.y)).small();
                } else {
                    ui.text("Preview only until you pick one.").small();
                }
            });
        } else {
            self.offset.cm = 0;
        }
        ui.text(match self.mode {
            Mode::Helper => "Click your stack tile. It returns after the move.",
            Mode::Aim => "Click a destination to pin the preview.",
            Mode::Axis(0, ..) => "Moving along X. Click a tile to set the preview.",
            Mode::Axis(1, ..) => "Moving along Y. Click a tile to set the preview.",
            Mode::Axis(..) => "Move up or down the room. Click to set Z.",
            _ => "Use arrow keys for X and Y, or click an axis in the room.",
        })
        .small();
        for (i, axis) in AXES.iter().enumerate() {
            if i == 2 && !self.offset.stack {
                continue;
            }
            ui.id(axis, |ui| {
                ui.enabled(i != 2 || self.offset.stack, |ui| {
                    ui.row(|ui| {
                        let (value, limit) = match i {
                            0 => (&mut self.offset.x, info.width.max(1)),
                            1 => (&mut self.offset.y, info.length.max(1)),
                            _ => (&mut self.offset.cm, 8000),
                        };
                        if ui
                            .button(if i == 2 { "-" } else { "<" })
                            .tip(format!("Decrease {axis}"))
                            .clicked()
                        {
                            *value = (*value - 1).max(-limit);
                        }
                        if i == 2 {
                            let mut z = *value as f32 / 100.0;
                            if ui.slider(axis, &mut z, -80.0..=80.0).step(0.01).changed() {
                                *value = (z * 100.0).round() as i32;
                            }
                        } else {
                            ui.slider(axis, value, -limit..=limit);
                        }
                        if ui
                            .button(if i == 2 { "+" } else { ">" })
                            .tip(format!("Increase {axis}"))
                            .clicked()
                        {
                            *value = (*value + 1).min(limit);
                        }
                    });
                });
            });
        }
        let valid = self.offset_fields(ui, info);
        if before != self.offset {
            self.dirty = true;
            self.mode = Mode::Adjust;
        }
        if self.dirty {
            self.rebuild();
        }
        let count = self.plan.moves.len();
        let blocked = self.plan.blocked.len();
        if blocked > 0 {
            ui.text(format!(
                "{count} ready, {blocked} blocked. Red items stay put."
            ))
            .bold()
            .color(WARNING);
            let (&id, why) = self.plan.blocked.first_key_value().unwrap();
            ui.text(format!("{}  {why}", label(&self.selected[&id])))
                .small();
        } else if let Some(step) = self.plan.moves.first() {
            ui.text(format!(
                "{count} ready. First tile ({}, {}), height {:.2}",
                step.tile.x, step.tile.y, step.height
            ))
            .bold();
        } else {
            ui.text("Choose a new position to preview the move.")
                .small();
        }
        if count > GHOSTS {
            ui.text(format!(
                "Purple marks starting tiles. Yellow marks {} destinations without ghosts.",
                count - GHOSTS
            ))
            .small();
        } else {
            ui.text("Purple marks the original positions.")
                .small()
                .color(Color::rgb(104, 65, 147));
        }
        ui.text(match (self.offset.stack, self.offset.flat) {
            (true, true) => "All items use the lowest selected height plus Z.",
            (true, false) => "Use + / - or Page Up / Down for 0.01 height steps.",
            (false, true) => "Only items that can land at the same height will move.",
            (false, false) if !self.terrain.known() => {
                "Estimated stacking. Re-enter for the room's blocked tiles."
            }
            _ => "Natural stacking estimates heights. Use a stacker to set Z.",
        })
        .small();
        ui.row(|ui| {
            let can = valid
                && count > 0
                && self.mode == Mode::Adjust
                && (!self.offset.stack || self.helper.is_some());
            ui.enabled(can, |ui| {
                let mut question = format!(
                    "Move {} to the previewed positions?",
                    crate::count(count, "item")
                );
                if blocked > 0 {
                    question.push_str(&format!(
                        " {} will stay in place.",
                        crate::count(blocked, "red item")
                    ));
                }
                if self.offset.stack {
                    question.push_str(" The stack tile will be moved and returned.");
                }
                question.push_str(" Stopping leaves completed moves in place.");
                // A single, unblocked quick move already has a pinned destination.
                let direct =
                    self.quick && self.selected.len() == 1 && blocked == 0 && !self.offset.stack;
                let agreed = ui.id(("move", self.revision), |ui| {
                    let button = ui.button("Move here");
                    if direct {
                        button.tip("Move this item now").clicked()
                    } else {
                        button.confirm(question).clicked()
                    }
                });
                if agreed && can {
                    self.apply();
                }
            });
            if self.mode == Mode::Aim {
                if ui.link("Pin preview").clicked() {
                    self.mode = Mode::Adjust;
                }
            } else if ui.link("Pick destination").clicked() {
                self.edits = Default::default();
                self.mode = Mode::Aim;
            }
            if ui.link("Reset").clicked() {
                self.edits = Default::default();
                self.mode = Mode::Adjust;
                self.offset = Offset {
                    stack: self.offset.stack,
                    ..Default::default()
                };
                self.rebuild();
            }
        });
        ui.row(|ui| {
            if ui.link("Edit selection").clicked() {
                self.edit_selection(false);
            }
            if ui.link("Cancel move").clicked() {
                self.cancel();
            }
        });
    }
}
