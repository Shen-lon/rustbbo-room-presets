mod area;
mod bindings;
mod club;
mod decode;
mod details;
mod errors;
mod export;
mod import;
#[cfg(test)]
mod import_tests;
mod markers;
mod placement;
mod plan;
mod pose;
mod preset;
mod preview;
mod reader;
mod restore;
mod save;
#[cfg(test)]
mod selected_tile_test;
mod space;
mod staging;
mod style;
mod supply;
#[cfg(test)]
mod tests;
use area::{Area, Pick, Picker};
use export::{Export, Step};
use plugins::prelude::*;
use preset::{Details, Index};

enum Snapshot {
    Collected(Vec<Furni>, Option<Area>),
    Indexing(Box<Index>),
}

#[plugin]
struct RoomPresets {
    #[default("Inventory only")]
    source: String,
    #[default("Natural stacking")]
    stacking: String,
    #[default("1 × 1")]
    stack_size: String,
    save_outside: bool,
    #[skip]
    changing_settings: bool,
    #[skip]
    height_test: Option<style::Handles>,
    #[skip]
    ghost_style: style::Style,
    #[skip]
    importing: Option<Box<import::Import>>,
    #[skip]
    club: club::Club,
    #[skip]
    label: String,
    #[skip]
    data: Details,
    #[skip]
    picker: Option<Picker>,
    #[skip]
    snapshot: Option<(i32, Snapshot)>,
    #[skip]
    job: Option<Export>,
    #[skip]
    status: String,
    #[skip]
    last: String,
    #[skip]
    latest: Vec<u8>,
}

impl RoomPresets {
    fn clear_height_test(&mut self) -> bool {
        let Some(handles) = self.height_test.take() else {
            return false;
        };
        handles.remove();
        true
    }

    fn style_changed(&mut self) {
        if let Some(ghosts) = &mut self.height_test {
            ghosts.repaint(self.ghost_style);
        } else if let Some(job) = &mut self.importing {
            job.repaint(self.ghost_style);
        }
    }

    fn notice(&mut self, message: impl Into<String>) {
        self.status = message.into();
        Chat.notice(format!("Room Presets • {}", self.status));
    }

    fn stop(&mut self, message: &str) {
        if self.job.take().is_some() || self.snapshot.take().is_some() {
            self.notice(message)
        }
    }

    fn ready_room(&self) -> Result<RoomInfo, String> {
        if self.importing.is_some() {
            return Err("Use Back to presets before starting another job.".into());
        }
        if self.job.is_some() || self.snapshot.is_some() {
            return Err("An export is active. Open :presets for progress.".into());
        }
        let info = Room.info().ok_or("Enter a room first.")?;
        if !Wired.can_edit() {
            return Err("You need WIRED editing rights in this room.".into());
        }
        Ok(info)
    }

    fn open_import(&mut self, words: &str) -> Result<(), String> {
        let (filename, destination) = preview::command(words)?;
        if filename.is_empty()
            && let Some(tile) = destination
            && let Some(job) = &mut self.importing
        {
            return job.request_origin(tile);
        }
        let info = self.ready_room()?;
        if !info.can_build() {
            return Err("You need room building rights to import.".into());
        }
        self.picker = None;
        self.changing_settings = false;
        let opts = supply::Options::from_settings(&self.source, &self.stacking, &self.stack_size);
        let mut import = import::Import::new(info, opts, &self.last);
        if let Some(tile) = destination {
            import.request_origin(tile)?;
        }
        if !filename.trim().is_empty() {
            import.open_file(filename)?
        }
        self.status.clear();
        self.clear_height_test();
        self.importing = Some(Box::new(import));
        Ok(())
    }

    fn preferences(&mut self, ui: &mut Ui) {
        ui.title("Import settings");
        let labels = |opts: &[&str]| opts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        supply::Source::picker(ui, &mut self.source);
        ui.text(
            "Preferred sources fall back to the other source when needed. No purchases are made.",
        )
        .small();
        ui.separator();
        ui.pick_text("Stacking", &mut self.stacking, &labels(&supply::HELPERS));
        let sizes = supply::SIZES.map(|(label, _)| label);
        ui.pick_text("Stack tile size", &mut self.stack_size, &labels(&sizes));
        ui.text(match self.stacking.as_str(){
            "Choose in room"=>"Select a matching Magic Tile in your room. It returns to its starting position.",
            "Drop a spare"=>"Reserve an extra Magic Tile from your selected source. It shares the empty area with parked triggers.",
            _=>"Natural stacking uses the current stack height. Pick another mode to set custom heights."
        }).small();
        ui.text("Changes update the preview. A confirmed import keeps its original settings.")
            .small();
        if let Some(job) = self.importing.as_mut() {
            let options =
                supply::Options::from_settings(&self.source, &self.stacking, &self.stack_size);
            job.sync_options(options, &mut self.club);
        }
    }

    fn select_area(&mut self) {
        match self.ready_room() {
            Ok(info) => {
                self.changing_settings = false;
                self.status.clear();
                self.picker = Some(Picker::new(info.id));
            }
            Err(error) => self.notice(error),
        }
    }

    fn start(&mut self, area: Option<Area>) -> Result<(), String> {
        let info = self.ready_room()?;
        self.changing_settings = false;
        if let Some(area) = area {
            area.validate(&info)?
        }
        self.picker = None;
        // The SDK decodes a complete furniture vector on the call's turn.
        // Give sorting and indexing their own Wasm execution budget.
        self.snapshot = Some((info.id, Snapshot::Collected(Furniture.all(), area)));
        Ok(())
    }

    fn affects_export(&self, furni: &Furni) -> bool {
        let area = match self.snapshot.as_ref() {
            Some((_, Snapshot::Collected(_, area))) => *area,
            Some((_, Snapshot::Indexing(index))) => index.layout.area,
            None => self.job.as_ref().and_then(|job| job.layout.area),
        };
        area.is_none_or(|a| furni.tile.is_none_or(|tile| a.contains(tile)))
    }

    fn prepare(&mut self, room: i32, snapshot: Snapshot) -> Result<(), String> {
        let mut index = match snapshot {
            Snapshot::Collected(items, area) => Box::new(Index::with_outside(
                items,
                area,
                (area.is_some() && self.save_outside).then_some(room),
            )?),
            Snapshot::Indexing(index) => index,
        };
        if !index.process(&self.data)? {
            self.snapshot = Some((room, Snapshot::Indexing(index)));
            return Ok(());
        }
        let layout = index.layout;
        let msg = format!(
            "Exporting {} floor items and {} WIREDs. See :presets for progress.",
            layout.floor_count(),
            layout.boxes.len()
        );
        self.job = Some(Export::new(room, layout));
        self.notice(msg);
        Ok(())
    }

    fn save(&mut self, job: Export, bytes: Vec<u8>) -> Result<(), String> {
        let layout = &job.layout;
        let file = export::file_name(&self.label, job.room, &Storage.names())?;
        // The SDK's single-message limit also includes the filename and call
        // envelope. Keep a copy so a full storage folder doesn't lose the work.
        if bytes.len() > plugins::files::LARGEST - 128 {
            return Err("This export exceeds Rustbbo's 8 MB message limit.".into());
        }
        self.latest = bytes;
        if !Storage.write_bytes(&file, &self.latest) {
            self.last.clear();
            return Err("File could not be saved. Check the 8 MB storage limit. Use Copy JSON now to keep this export.".into());
        }
        self.last = file;
        let mut msg = format!(
            "Saved {} • {} floor items, {} WIREDs.",
            self.last,
            layout.floor_count(),
            layout.completed - job.skipped
        );
        if job.skipped > 0 {
            msg.push(' ');
            msg.push_str(&job.skip_summary());
        }
        if layout.walls > 0 {
            msg.push_str(&format!(" Skipped {} wall items.", layout.walls))
        }
        if layout.saved_links > 0 {
            msg.push_str(&format!(
                " {} outside links saved by ID.",
                layout.saved_links
            ));
        }
        if layout.omitted_links > 0 {
            msg.push_str(&format!(
                " {} links outside the floor selection skipped.",
                layout.omitted_links
            ))
        }
        if layout.omitted_bindings > 0 {
            msg.push_str(&format!(
                " {} snapshot bindings outside the selection skipped.",
                layout.omitted_bindings
            ));
        }
        if layout.missing_details > 0 {
            msg.push_str(&format!(
                " {} items lack full state or color data. Re-enter with the plugin on for details.",
                layout.missing_details
            ))
        }
        self.notice(msg);
        Ok(())
    }

    fn copy(&mut self) {
        if let Ok(text) = std::str::from_utf8(&self.latest) {
            Clipboard.write(text);
            Chat.notice("Room Presets • JSON copied.");
        } else {
            self.notice("Could not read the previous export.");
        }
    }
}

#[events]
impl Events for RoomPresets {
    fn click(&mut self, click: &mut Click) {
        if self
            .importing
            .as_mut()
            .is_some_and(|job| job.choose(&click.target, click.tile))
        {
            click.cancel();
            return;
        }
        if let Some(picker) = &mut self.picker
            && picker.choose(&click.target, click.tile)
        {
            click.cancel();
        }
    }

    fn double_click(&mut self, click: &mut DoubleClick) {
        if self
            .importing
            .as_mut()
            .is_some_and(|job| job.choose(&click.target, click.tile))
        {
            click.cancel();
            return;
        }
        if let Some(picker) = &mut self.picker
            && picker.choose(&click.target, click.tile)
        {
            click.cancel();
        }
    }

    fn key_pressed(&mut self, press: &mut KeyPress) {
        if press.key == Key::Escape
            && (self.clear_height_test()
                || self.picker.take().is_some()
                || self.importing.as_mut().is_some_and(|job| job.escape()))
        {
            press.cancel();
        }
    }

    #[packets(
        Incoming::CatalogIndex,
        Incoming::CatalogPage,
        Incoming::BuildersClubSubscriptionStatus,
        Incoming::BuildersClubFurniCount,
        Incoming::WiredSaveSuccess,
        Incoming::WiredValidationError,
        Incoming::Objects,
        Incoming::ObjectAdd,
        Incoming::ObjectUpdate,
        Incoming::WiredAllVariablesDiffs,
        Incoming::WiredFurniAction,
        Incoming::WiredFurniAddon,
        Incoming::WiredFurniCondition,
        Incoming::WiredFurniSelector,
        Incoming::WiredFurniTrigger,
        Incoming::WiredFurniVariable
    )]
    fn packet_in(&mut self, packet: &mut PacketIn) {
        self.club.receive(packet);
        if let Some(job) = self.importing.as_mut() {
            job.receive(packet)
        }
        if matches!(
            packet.name,
            Incoming::Objects | Incoming::ObjectAdd | Incoming::ObjectUpdate
        ) {
            if let Ok(rows) = details::details(packet.name, &packet.body) {
                for d in rows {
                    self.data.insert(d.id, d);
                }
            }
        } else if let Some(job) = self.job.as_mut()
            && job.receive(packet.name, &packet.body, Clock.open_for())
        {
            packet.cancel();
        }
    }

    fn room_left(&mut self, _left: &RoomLeft) {
        self.clear_height_test();
        if let Some(mut job) = self.importing.take() {
            job.clear_ghosts();
            self.club.cancel();
            self.notice("Import closed. Check the room for placed furniture and any stack tile.");
        }
        self.picker = None;
        self.data.clear();
        self.stop("Export cancelled because you left the room.");
    }

    fn furni_removed(&mut self, removed: &FurniRemoved) {
        if let Some(job) = self.importing.as_mut() {
            job.removed(&removed.furni)
        }
        if !removed.furni.id.on_wall {
            self.data.remove(&removed.furni.id.number);
            if self.affects_export(&removed.furni) {
                self.stop("Floor furniture was removed. Restart for a consistent export.");
            }
        }
    }

    fn furni_added(&mut self, added: &FurniAdded) {
        if let Some(job) = self.importing.as_mut() {
            job.added(&added.furni)
        }
        if !added.furni.id.on_wall && self.affects_export(&added.furni) {
            self.stop("Floor furniture was added. Restart for a consistent export.")
        }
    }

    fn furni_moved(&mut self, moved: &FurniMoved) {
        if let Some(job) = self.importing.as_mut() {
            job.moved(&moved.furni)
        }
    }

    fn furni_gone(&mut self, gone: &FurniGone) {
        if let Some(job) = self.importing.as_mut() {
            job.gone(&gone.furni)
        }
    }
}

#[actions]
impl RoomPresets {
    /// Style import and test ghosts. Try :ghoststyle 60 cyan, 60 plain, off, on or reset.
    #[command("ghoststyle")]
    fn ghost_style_command(&mut self, words: String) {
        let style = match self.ghost_style.changed(&words) {
            Ok(style) => style,
            Err(message) => {
                self.notice(message);
                return;
            }
        };
        if self.ghost_style != style {
            self.ghost_style = style;
            self.style_changed();
        }
        self.notice(style.description());
    }

    /// Toggle three local copies above a floor item. Hover an item to choose it.
    #[command("heighttest")]
    fn height_test_command(&mut self) {
        if self.clear_height_test() {
            return;
        }
        if self.importing.is_some() {
            self.notice("Use Back to presets before starting the height test.");
            return;
        }
        let valid = |f: &Furni| {
            !f.id.on_wall
                && !f.class.on_wall
                && f.tile.is_some()
                && f.height.is_finite()
                && !f.class.code.is_empty()
                && f.class.code.len() <= 500
        };
        let Some(f) = Furniture
            .under_pointer()
            .filter(valid)
            .or_else(|| Furniture.all().into_iter().find(valid))
        else {
            self.notice("Enter a room with floor furniture to use :heighttest.");
            return;
        };
        let Some(tile) = f.tile else { return };
        let status = format!(
            "Preview above {} at ({}, {}). Style it in :presets or press Esc to clear.",
            f.class.code, tile.x, tile.y
        );
        let template = f.class.ghost(tile).direction(f.direction).state(f.state);
        let ghosts = (1..=3)
            .map(|i| template.clone().height(f.height + i as f32 * 1.5))
            .collect();
        self.ghost_style.show();
        let mut handles = style::Handles::default();
        handles.update(ghosts, self.ghost_style);
        self.height_test = Some(handles);
        self.notice(status);
    }

    #[settings]
    fn settings(&mut self, ui: &mut Ui) {
        self.preferences(ui)
    }

    /// Preview a file or choose one. Optional X Y, e.g. :importpreset my-room.json 4 3.
    #[command("importpreset")]
    fn import_preset(&mut self, words: String) {
        if let Err(why) = self.open_import(&words) {
            self.notice(why)
        }
        Self::PANEL.open();
    }

    #[overlay]
    fn area_preview(&mut self, over: &mut Overlay) {
        if let Some(job) = self.importing.as_mut() {
            job.draw(over)
        }
        if let Some(picker) = self.picker {
            picker.draw(over)
        }
    }

    /// Import or export a preset and choose furniture and stack tile settings.
    #[window("Room Presets", width = 350)]
    #[command("presets")]
    fn panel(&mut self, ui: &mut Ui) {
        if self.changing_settings {
            self.preferences(ui);
            if ui.button("Done").clicked() {
                self.changing_settings = false
            }
            return;
        }
        if let Some(job) = self.importing.as_mut() {
            if job.view(
                ui,
                &self.latest,
                &mut self.club,
                &mut self.source,
                &mut self.ghost_style,
            ) {
                self.importing = None;
            } else if job.in_preview() && ui.link("Stacking settings").clicked() {
                self.changing_settings = true;
            }
            return;
        }
        if self.height_test.is_some() {
            ui.title("Ghost preview");
            if self.ghost_style.controls(ui) {
                self.style_changed();
            }
            if ui.link("Clear preview").clicked() {
                self.clear_height_test();
            }
            ui.separator();
        }
        if self.snapshot.is_some() {
            ui.text("Indexing the room…");
            if ui.button("Cancel export").clicked() {
                self.stop("Export cancelled.")
            }
            return;
        }
        if let Some(job) = self.job.as_mut() {
            let layout = &job.layout;
            let total = layout.boxes.len();
            let done = layout.completed;
            ui.title(format!("{} floor items", layout.floor_count()));
            ui.progress(
                format!("{done} / {total} WIREDs"),
                done as f32 / total.max(1) as f32,
            );
            if job.paused.is_none() {
                ui.text(job.status());
            }
            if job.skipped > 0 {
                ui.text(job.skip_summary()).small();
            }
            let can_skip = job.can_skip();
            if can_skip {
                ui.text("Skip keeps the box in the JSON without its settings.")
                    .small();
            }
            match errors::controls(
                ui,
                job.paused.as_deref(),
                &mut job.always_skip,
                true,
                can_skip,
            ) {
                errors::Action::Retry => job.retry(),
                errors::Action::Skip => {
                    if let Some(reason) = job.skip() {
                        Chat.notice(format!("Export skipped • {reason}"));
                    }
                }
                errors::Action::Wait => {}
            }
            if ui.button("Cancel export").clicked() {
                self.stop("Export cancelled.")
            }
            return;
        }
        if self.picker.is_none() {
            ui.title("Import");
            ui.row(|ui| {
                if ui.button("Import preset").clicked()
                    && let Err(why) = self.open_import("")
                {
                    self.notice(why)
                }
                if ui.button("Settings").clicked() {
                    self.changing_settings = true
                }
            });
            ui.text(format!("{}  •  {}", self.source, self.stacking))
                .small();
            ui.separator();
        }
        ui.title("Export");
        ui.input("File name", &mut self.label)
            .placeholder("Use room ID")
            .longest(44);
        if let Some(picker) = self.picker {
            ui.separator();
            ui.toggle(
                "Save outside the range furnis by ID",
                &mut self.save_outside,
            );
            ui.text(if self.save_outside {
                "Keep WIRED links to furniture outside this area. These links only work in this room."
            } else {
                "Only furniture inside the area will be linked."
            }).small();
            match picker.pick {
                Pick::First => {
                    ui.text("Click the first corner in the room.");
                }
                Pick::Opposite(tile) => {
                    ui.text(format!(
                        "First corner ({}, {}). Click the opposite corner.",
                        tile.x, tile.y
                    ));
                    if ui.link("Use just this tile").clicked() {
                        self.picker = Some(Picker {
                            pick: Pick::Ready(Area::between(tile, tile)),
                            ..picker
                        });
                    }
                }
                Pick::Ready(area) => {
                    ui.text(area.label()).bold();
                    ui.text("Includes stacks anchored inside the selection.")
                        .small();
                    ui.row(|ui| {
                        if ui.button("Export area").clicked() {
                            if Room.info().is_none_or(|r| r.id != picker.room) {
                                self.picker = None;
                                self.notice("Room changed. Please select an area again.");
                            } else if let Err(why) = self.start(Some(area)) {
                                self.notice(why)
                            }
                        }
                        if ui.button("Reselect").clicked() {
                            self.select_area()
                        }
                    });
                }
            }
            if ui.link("Clear selection").clicked() {
                self.picker = None
            }
        } else {
            ui.row(|ui| {
                if ui
                    .button("Export all")
                    .tip("Save the whole room, including WIRED")
                    .clicked()
                {
                    self.export_room()
                }
                if ui.button("Select area").clicked() {
                    self.select_area()
                }
            });
            ui.text("Includes floor furniture, WIRED and snapshots. Existing files are kept.")
                .small();
        }
        if !self.status.is_empty() {
            ui.separator();
            ui.text(&self.status);
        }
        if !self.latest.is_empty() {
            if !self.last.is_empty() {
                ui.text(format!("Last file • {}", self.last)).small();
            }
            if ui.button("Copy JSON").clicked() {
                self.copy()
            }
        }
    }

    /// Save all floor furniture and WIRED in the current room.
    #[command("exportall")]
    fn export_all(&mut self) {
        self.export_room()
    }

    /// Export the current room with its WIRED settings.
    #[command("exportroom")]
    fn export_room(&mut self) {
        if let Err(why) = self.start(None) {
            self.notice(why)
        }
    }

    /// Export a rectangle by its two inclusive corners, e.g. :exportarea 4 3 8 6.
    #[command("exportarea")]
    fn export_area(&mut self, words: String) {
        if words.trim().is_empty() {
            self.select_area();
            Self::PANEL.open();
        } else if let Err(why) = Area::parse(&words).and_then(|area| self.start(Some(area))) {
            self.notice(why)
        }
    }

    #[every(Duration::from_millis(200))]
    fn advance(&mut self) {
        if let Some(job) = self.importing.as_mut() {
            job.tick(&mut self.club, self.ghost_style);
            return;
        }
        if self.picker.is_some_and(|p| Clock.open_for() >= p.expires) {
            self.picker = None;
            self.status = "Selection expired. Choose Select area to try again.".into();
        }
        if let Some((room, furniture)) = self.snapshot.take() {
            if let Err(why) = self.prepare(room, furniture) {
                self.notice(why)
            }
            return;
        }
        let Some(job) = self.job.as_mut() else { return };
        if job.paused.is_some() {
            return;
        }
        if Room.info().is_none_or(|r| r.id != job.room) || !Wired.can_edit() {
            self.stop("Room or editing rights changed. Export cancelled.");
            return;
        }
        match job.step(Clock.open_for(), |tile| Room.floor_height(tile)) {
            Ok(Step::Wait) => {}
            Ok(Step::Variables) => Outgoing::WiredGetAllVariablesDiffs.send(0i32),
            Ok(Step::Open(id)) => Outgoing::Open.send(id),
            Ok(Step::Save) => {
                // Bytes crossing the host boundary also consume a Wasm budget.
                if let Some(bytes) = job.encoded.take() {
                    let job = self.job.take().unwrap();
                    if let Err(why) = self.save(job, bytes) {
                        self.notice(why)
                    }
                } else {
                    match job.layout.encode() {
                        Ok(bytes) => job.encoded = Some(bytes),
                        Err(why) => self.stop(&why),
                    }
                }
            }
            Err(error) => {
                job.paused = Some(error);
                if job.always_skip
                    && let Some(reason) = job.skip()
                {
                    Chat.notice(format!("Export skipped • {reason}"));
                } else if let Some(reason) = &job.paused {
                    let message = format!("Paused. {reason} Open :presets for options.");
                    self.notice(message);
                }
            }
        }
    }
}
