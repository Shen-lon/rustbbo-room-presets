use super::*;

impl RoomPresets {
    pub(super) fn preview_last(&mut self) -> Result<(), String> {
        if self.latest.is_empty() {
            return Err("Copy a tile or area first.".into());
        }
        self.library.requested = None;
        self.next_tab = Some("Paste");
        let name = if self.last.is_empty() {
            "Last copy"
        } else {
            &self.last
        };
        self.start_paste((name.to_owned(), self.latest.clone()))
    }

    pub(super) fn duplicate_picker(&mut self, kind: Duplicate) {
        if !self.enter_layouts() {
            return;
        }
        if !self.layout_running() {
            self.clear_paste_preview();
            self.library.requested = None;
            self.picker = None;
            self.select_area();
            if let Some(p) = self.picker.as_mut() {
                p.duplicate = Some(kind);
            }
        }
        Self::PANEL.open();
    }

    pub(super) fn pick_copy(&mut self, target: &Target, under: Option<Tile>) -> bool {
        let Some(picker) = &mut self.picker else {
            return false;
        };
        if !picker.choose(target, under) {
            return false;
        }
        if picker.duplicate.is_some()
            && let Pick::Ready(area) = picker.pick
        {
            if Room.info().is_none_or(|r| r.id != picker.room) {
                self.picker = None;
                self.notice("Room changed. Select the area again.");
            } else {
                match self.start(Some(area)) {
                    Ok(()) => self.duplicate = true,
                    Err(why) => {
                        self.picker = None;
                        self.notice(why);
                    }
                }
            }
        }
        true
    }

    pub(super) fn duplicate_buttons(&mut self, ui: &mut Ui) {
        ui.grid(2, |ui| {
            if ui
                .button("Duplicate tile")
                .tip("Click a stack to preview a copy")
                .clicked()
            {
                self.duplicate_picker(Duplicate::Tile);
            }
            if ui
                .button("Duplicate area")
                .tip("Pick two corners to preview a copy")
                .clicked()
            {
                self.duplicate_picker(Duplicate::Area);
            }
        });
    }

    pub(super) fn duplicate_view(&self, ui: &mut Ui, kind: Duplicate, pick: Pick) -> bool {
        ui.title(if kind == Duplicate::Tile {
            "Duplicate tile"
        } else {
            "Duplicate area"
        });
        ui.text(match (kind, pick) {
            (Duplicate::Tile, _) => "Click a tile to copy its entire stack.",
            (_, Pick::First) => "Click the first corner.",
            _ => "Click the opposite corner.",
        })
        .bold();
        ui.text("A paste preview opens automatically. No file is saved.")
            .small();
        ui.button("Cancel selection").clicked()
    }
}
