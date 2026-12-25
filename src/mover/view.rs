use super::*;
const AXES: [(&str, Color); 3] = [
    ("X", Color::rgb(252, 166, 63)),
    ("Y", Color::rgb(71, 222, 145)),
    ("Z", CYAN),
];
const INK: Color = Color::rgb(15, 42, 55);
const WARNING: Color = Color::rgb(157, 35, 37);

fn label(f: &Furni) -> &str {
    if f.class.name.is_empty() {
        &f.class.code
    } else {
        &f.class.name
    }
}

impl Mover {
    pub(super) fn handles(&self) -> Vec<(usize, Tile)> {
        let Some(pivot) = self.pivot() else {
            return Vec::new();
        };
        let p = self.offset.to(pivot);
        let mut handles = Vec::new();
        for (i, (dx, dy)) in [(1, 0), (0, 1), (-1, -1)].into_iter().enumerate() {
            if i == 2 && !self.offset.stack {
                break;
            }
            for n in [2, -2, 1, -1] {
                let t = Tile {
                    x: p.x + dx * n,
                    y: p.y + dy * n,
                };
                if Room.floor_height(t).is_some() {
                    handles.push((i, t));
                    break;
                }
            }
        }
        handles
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
        if !self.mode.preview() {
            return;
        }
        if let Some(p) = self.pivot() {
            let p = self.offset.to(p);
            for (i, t) in self.handles() {
                let (_, color) = AXES[i];
                let active = matches!(self.mode,Mode::Axis(n,..) if n==i);
                let width = if active { 5 } else { 3 };
                over.tile(p).line_to(t).color(INK).width(width + 2);
                over.tile(p).line_to(t).color(color).width(width);
                over.tile(t)
                    .paint(color)
                    .opacity(if active { 85 } else { 43 });
                // The arrows point outwards, including in mirrored rooms.
                let right = (t.x - p.x > t.y - p.y) != Camera.is_mirrored();
                let down = t.x + t.y > p.x + p.y;
                let arrow = match (i, down, right) {
                    (0, true, true) => image!("x-dr.png"),
                    (0, true, false) => image!("x-dl.png"),
                    (0, false, true) => image!("x-ur.png"),
                    (0, false, false) => image!("x-ul.png"),
                    (1, true, true) => image!("y-dr.png"),
                    (1, true, false) => image!("y-dl.png"),
                    (1, false, true) => image!("y-ur.png"),
                    (1, false, false) => image!("y-ul.png"),
                    (_, true, _) => image!("z-d.png"),
                    _ => image!("z-u.png"),
                };
                over.tile(t).image(arrow).moved(0, 22);
            }
        }
        for &id in self.plan.blocked.keys() {
            if let Some(t) = self.selected[&id].tile {
                over.tile(t).paint(RED).opacity(42);
            }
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
        ui.title("Move furniture");
        ui.grid(3, |ui| {
            for (label, mode) in [
                ("Items", Mode::Items),
                ("Stack", Mode::Stack),
                ("Area", Mode::Area(None)),
            ] {
                if ui.button(label).clicked() {
                    self.mode = mode;
                    self.message.clear();
                }
            }
        });
        ui.text(match self.mode {
            Mode::Stack => "Click a tile to select the entire stack.",
            Mode::Area(None) => "Click the first corner of the area.",
            Mode::Area(Some(_)) => "Now click the opposite corner.",
            Mode::Items => "Click furniture to add or remove it from the group.",
            _ => "Choose Items, Stack or Area to begin.",
        })
        .small();
        ui.separator();
        let n = self.selected.len();
        if n == 0 {
            ui.text("Nothing selected").bold();
            ui.text("You can combine selections, up to 200 pieces.")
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
                    self.mode = Mode::Adjust;
                    self.rebuild();
                }
                if ui.link("Clear selection").clicked() {
                    self.reset();
                    self.message.clear();
                }
            });
        }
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
            Mode::Aim => "Point at a destination and click to set it.",
            Mode::Axis(0, ..) => "Moving along X. Click a tile to set the preview.",
            Mode::Axis(1, ..) => "Moving along Y. Click a tile to set the preview.",
            Mode::Axis(..) => "Move up or down the room. Click to set Z.",
            _ => "Drag a slider or click a room arrow, point, then click to set.",
        })
        .small();
        for (i, (axis, _)) in AXES.iter().enumerate() {
            ui.id(axis, |ui| {
                ui.enabled(i != 2 || self.offset.stack, |ui| {
                    ui.row(|ui| {
                        let step = if i == 2 { 10 } else { 1 };
                        let (value, limit) = match i {
                            0 => (&mut self.offset.x, info.width.max(1)),
                            1 => (&mut self.offset.y, info.length.max(1)),
                            _ => (&mut self.offset.cm, 8000),
                        };
                        if ui.button("<").tip(format!("Decrease {axis}")).clicked() {
                            *value = (*value - step).max(-limit);
                        }
                        if i == 2 {
                            let mut z = *value as f32 / 100.0;
                            if ui.slider(axis, &mut z, -80.0..=80.0).step(0.01).changed() {
                                *value = (z * 100.0).round() as i32;
                            }
                        } else {
                            ui.slider(axis, value, -limit..=limit);
                        }
                        if ui.button(">").tip(format!("Increase {axis}")).clicked() {
                            *value = (*value + step).min(limit);
                        }
                    });
                });
            });
        }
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
        ui.text(match (self.offset.stack, self.offset.flat) {
            (true, true) => "All items use the lowest selected height plus Z.",
            (true, false) => "Z adjusts the group together. The arrows step by 0.10.",
            (false, true) => "Only items that can land at the same height will move.",
            (false, false) if !self.terrain.known() => {
                "Estimated stacking. Re-enter for the room's blocked tiles."
            }
            _ => "Natural stacking estimates heights. Use a stacker to set Z.",
        })
        .small();
        ui.row(|ui| {
            let can = count > 0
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
                // Bind the confirmation to the actual preview the user saw.
                let agreed = ui.id(("move", self.revision), |ui| {
                    ui.button("Move here").confirm(question).clicked()
                });
                if agreed && can {
                    self.apply();
                }
            });
            if ui.link("Pick destination").clicked() {
                self.mode = Mode::Aim;
            }
            if ui.link("Reset").clicked() {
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
                self.mode = Mode::Items;
                self.clear_visuals();
                self.plan = Plan::default();
                self.helper = None;
                self.offset = Offset::default();
                self.render();
                self.message.clear();
            }
            if ui.link("Cancel move").clicked() {
                self.cancel();
            }
        });
    }
}
