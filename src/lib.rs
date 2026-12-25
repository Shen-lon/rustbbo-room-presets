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
mod library;
mod markers;
mod mover;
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
mod shortcuts;
mod space;
mod staging;
mod style;
mod supply;
#[cfg(test)]
mod tests;
use area::{Area, Duplicate, Pick, Picker};
use export::{Export, Step};
use plugins::prelude::*;
use preset::{Details, Index};

fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn contents(items: usize, wired: usize) -> String {
    let mut label = count(items, "item");
    if wired > 0 {
        label.push_str(&format!(", {wired} WIRED"));
    }
    label
}

enum Snapshot {
    Collected(Vec<Furni>, Option<Area>),
    Indexing(Box<Index>),
}

#[plugin]
struct RoomPresets {
    #[default("Inventory only")]
    source: String,
    #[default("Drop a spare")]
    stacking: String,
    #[default("1 × 1")]
    stack_size: String,
    #[skip]
    library: library::Library,
    #[skip]
    next_tab: Option<&'static str>,
    #[skip]
    changing_settings: bool,
    #[skip]
    ghost_style: style::Style,
    #[skip]
    mover: mover::Mover,
    #[skip]
    importing: Option<Box<import::Import>>,
    #[skip]
    prepared: Option<Box<import::Prepared>>,
    #[skip]
    club: club::Club,
    #[skip]
    label: String,
    #[skip]
    data: Details,
    #[skip]
    picker: Option<Picker>,
    #[skip]
    duplicate: bool,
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
    fn style_changed(&mut self) {
        if let Some(job) = &mut self.importing {
            job.repaint(self.ghost_style);
        }
    }

    fn notice(&mut self, message: impl Into<String>) {
        self.status = message.into();
        Chat.notice(&self.status);
    }

    fn stop(&mut self, message: &str) {
        if self.job.take().is_some() || self.snapshot.take().is_some() {
            self.notice(message)
        }
    }

    fn ready_room(&self) -> Result<RoomInfo, String> {
        if self.mover.running() {
            return Err("Finish moving furniture first.".into());
        }
        if self.importing.is_some() {
            return Err("Go back before starting another copy or paste.".into());
        }
        if self.job.is_some() || self.snapshot.is_some() {
            return Err("Still copying. Open :copy to check progress.".into());
        }
        let info = Room.info().ok_or("Enter a room first.")?;
        if !Wired.can_edit() {
            return Err("You need WIRED editing rights in this room.".into());
        }
        Ok(info)
    }

    // Only the active tool should own room clicks or ghosts. Keep this
    // transition out of the redraw loop. Both native windows may be drawn.
    fn leave_mover(&mut self) {
        self.mover.leave_window();
        Self::MOVE_WINDOW.close();
    }

    fn enter_layouts(&mut self) -> bool {
        Self::TOOLBOX.close();
        if self.mover.running() {
            Chat.notice("Finish the current move first.");
            Self::MOVE_WINDOW.open();
            return false;
        }
        self.leave_mover();
        true
    }

    fn layout_running(&self) -> bool {
        self.snapshot.is_some()
            || self.job.is_some()
            || self.importing.as_ref().is_some_and(|job| job.placing())
    }

    fn clear_paste_preview(&mut self) {
        if let Some(mut job) = self.importing.take() {
            job.clear_ghosts();
            self.prepared = job.into_prepared();
            self.club.cancel();
            self.library.invalidate();
        }
        self.changing_settings = false;
    }

    fn open_import(&mut self, words: &str) -> Result<(), String> {
        let (filename, destination) = preview::command(words)?;
        if filename.is_empty()
            && let Some(tile) = destination
            && let Some(job) = &mut self.importing
        {
            return job.request_origin(tile);
        }
        // Browsing saves works outside an editable room, just like the Paste tab.
        if words.trim().is_empty() && self.importing.is_some() {
            self.changing_settings = false;
            return Ok(());
        }
        if !words.trim().is_empty() {
            self.ready_room()?;
        }
        self.picker = None;
        self.changing_settings = false;
        self.library.invalidate();
        self.library.requested = destination;
        self.next_tab = Some("Paste");
        if !filename.is_empty() {
            self.start_paste(library::read(filename)?)?;
        }
        Ok(())
    }

    fn start_paste(&mut self, (name, bytes): (String, Vec<u8>)) -> Result<(), String> {
        let info = self.ready_room()?;
        if !info.can_build() {
            return Err("You need room building rights to paste.".into());
        }
        let opts = supply::Options::from_settings(&self.source, &self.stacking, &self.stack_size);
        let mut job = import::Import::new(
            info,
            opts,
            name,
            bytes,
            self.library.keep_links,
            self.prepared.take(),
        )?;
        if let Some(tile) = self.library.requested {
            job.request_origin(tile)?;
        }
        job.resume(&mut self.club)?;
        self.library.requested = None;
        self.status.clear();
        self.picker = None;
        self.importing = Some(Box::new(job));
        Ok(())
    }

    fn preferences(&mut self, ui: &mut Ui) {
        ui.title("Furniture");
        supply::Source::picker(ui, &mut self.source);
        ui.text(match supply::Source::parse(&self.source) {
            supply::Source::Owned => "Use only items you own.",
            supply::Source::Club => "Borrow only from Builders' Club.",
            supply::Source::PreferOwned => {
                "Borrow from Builders' Club if your inventory runs short."
            }
            supply::Source::PreferClub => "Use your inventory for anything you can't borrow.",
        })
        .small();
        ui.title("Stack tile");
        self.stacking = supply::stacking_label(&self.stacking).into();
        ui.pick_text(
            "Stacking",
            &mut self.stacking,
            &supply::HELPERS.map(String::from),
        );
        if self.stacking != supply::NATURAL {
            ui.pick_text(
                "Stack tile size",
                &mut self.stack_size,
                &supply::SIZES.map(|(label, _)| label.to_string()),
            );
        }
        ui.text(match self.stacking.as_str() {
            supply::EXISTING => "Select a tile in your room. It goes back when you're done.",
            supply::SPARE => {
                "Place a spare tile from your chosen source, then pick it up automatically."
            }
            _ => "Items land on the current stack. Some saved heights may need a stack tile.",
        })
        .small();
        if let Some(job) = self.importing.as_mut() {
            let options =
                supply::Options::from_settings(&self.source, &self.stacking, &self.stack_size);
            job.sync_options(options, &mut self.club);
        }
        if self.source != "Inventory only" {
            ui.title("Builders' Club");
            ui.text("Saved offers speed up pasting. Refresh if an item is missing.")
                .small();
            if ui.button("Refresh BC catalog").clicked() {
                self.club.invalidate();
                if let Some(job) = &mut self.importing {
                    job.refresh_catalog(&mut self.club);
                }
                self.notice("BC offers cleared. The next check will reload them.");
            }
        }
    }

    fn select_area(&mut self) {
        match self.ready_room() {
            Ok(info) => {
                self.leave_mover();
                self.changing_settings = false;
                self.status.clear();
                self.next_tab = Some("Copy");
                self.picker = Some(Picker::new(info.id));
            }
            Err(error) => self.notice(error),
        }
    }

    fn start(&mut self, area: Option<Area>) -> Result<(), String> {
        let info = self.ready_room()?;
        self.duplicate = false;
        self.leave_mover();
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
                area.is_some().then_some(room),
            )?),
            Snapshot::Indexing(index) => index,
        };
        if !index.process(&self.data)? {
            self.snapshot = Some((room, Snapshot::Indexing(index)));
            return Ok(());
        }
        let layout = index.layout;
        self.job = Some(Export::new(room, layout));
        Ok(())
    }

    fn save(&mut self, job: Export, bytes: Vec<u8>) -> Result<(), String> {
        let layout = &job.layout;
        let duplicate = std::mem::take(&mut self.duplicate);
        let temporary = layout.area.is_some() && (duplicate || self.label.trim().is_empty());
        // The SDK's single-message limit also includes the filename and call
        // envelope. Keep a copy so a full storage folder doesn't lose the work.
        if !temporary && bytes.len() > plugins::files::LARGEST - 128 {
            return Err("This save exceeds the 8 MB limit.".into());
        }
        self.latest = bytes;
        self.last.clear();
        let summary = contents(layout.floor_count(), layout.completed - job.skipped);
        let (notice, mut msg) = if temporary {
            (
                "Area copied. Use Last copy to paste.".to_owned(),
                format!("Copied {summary} to Last copy. No file saved."),
            )
        } else {
            let file = export::file_name(&self.label, job.room, &Storage.names())?;
            if !Storage.write_bytes(&file, &self.latest) {
                return Err("File could not be saved. Check the 8 MB storage limit. Use Copy JSON now to keep this copy.".into());
            }
            self.last = file;
            self.library.invalidate();
            (
                format!("Saved {}.", self.last),
                format!("Saved {} ({summary}).", self.last),
            )
        };
        if !duplicate {
            self.label.clear();
        }
        if job.skipped > 0 {
            msg.push(' ');
            msg.push_str(&job.skip_summary());
        }
        if layout.walls > 0 {
            msg.push_str(&format!(" Skipped {}.", count(layout.walls, "wall item")))
        }
        if layout.saved_links > 0 {
            msg.push_str(&format!(
                " Kept {} by ID.",
                count(layout.saved_links, "outside link")
            ));
        }
        if layout.omitted_links > 0 {
            msg.push_str(&format!(
                " Skipped {} outside the floor selection.",
                count(layout.omitted_links, "link")
            ))
        }
        if layout.omitted_bindings > 0 {
            msg.push_str(&format!(
                " Skipped {} outside the selection.",
                count(layout.omitted_bindings, "snapshot binding")
            ));
        }
        if layout.missing_details > 0 {
            msg.push_str(&format!(
                " Missing state or color data for {}. Re-enter with the plugin on for details.",
                count(layout.missing_details, "item")
            ))
        }
        self.status = msg;
        if duplicate && job.skipped == 0 {
            self.preview_last()?;
        } else {
            Chat.notice(notice);
        }
        Ok(())
    }

    fn copy_view(&mut self, ui: &mut Ui) {
        if let Some(Picker {
            duplicate: Some(kind),
            pick,
            ..
        }) = self.picker
        {
            if self.duplicate_view(ui, kind, pick) {
                self.picker = None;
            }
            return;
        }
        if self.picker.is_none() {
            ui.title("Copy straight to preview");
            self.duplicate_buttons(ui);
        }
        ui.title("Save a layout");
        ui.input("Save name", &mut self.label)
            .placeholder("Optional")
            .longest(44);
        if let Some(picker) = self.picker {
            match picker.pick {
                Pick::First => {
                    ui.text("Click the first corner in the room.").bold();
                }
                Pick::Opposite(tile) => {
                    ui.text(format!("First corner at ({}, {}).", tile.x, tile.y))
                        .small();
                    ui.text("Click the opposite corner.").bold();
                    if ui.link("Use just this tile").clicked() {
                        self.picker = Some(Picker {
                            pick: Pick::Ready(Area::between(tile, tile)),
                            ..picker
                        });
                    }
                }
                Pick::Ready(area) => {
                    ui.text(area.label()).bold();
                    ui.text("Includes stacks and links to furniture outside the area.")
                        .small();
                    let temporary = self.label.trim().is_empty();
                    if temporary {
                        ui.text("Use Last copy to paste. Enter a name to save a file.")
                            .small();
                    }
                    ui.row(|ui| {
                        if ui
                            .button(if temporary { "Copy area" } else { "Save" })
                            .clicked()
                        {
                            if Room.info().is_none_or(|r| r.id != picker.room) {
                                self.picker = None;
                                self.notice("Room changed. Select the area again.");
                            } else if let Err(why) = self.start(Some(area)) {
                                self.notice(why);
                            }
                        }
                        if ui.link("Select again").clicked() {
                            self.select_area();
                        }
                    });
                }
            }
            if ui.link("Cancel selection").clicked() {
                self.picker = None;
            }
        } else {
            ui.grid(2, |ui| {
                if ui.button("Save whole room").clicked() {
                    self.export_room();
                }
                if ui.button("Select area").clicked() {
                    self.select_area();
                }
            });
            ui.text("Leave the name blank for a temporary area or an automatic room filename.")
                .small();
        }
        if !self.status.is_empty() {
            ui.separator();
            ui.text(&self.status);
        }
        if !self.latest.is_empty() && self.picker.is_none() {
            ui.row(|ui| {
                if ui.button("Paste last copy").clicked()
                    && let Err(why) = self.preview_last()
                {
                    self.notice(why);
                }
                if ui.link("Copy JSON").clicked() {
                    self.copy();
                }
                if ui.link("View saves").clicked() {
                    self.next_tab = Some("Paste");
                }
            });
        }
    }

    fn copy(&mut self) {
        if let Ok(text) = std::str::from_utf8(&self.latest) {
            Clipboard.write(text);
            Chat.notice("Copied JSON to the clipboard.");
        } else {
            self.notice("Could not read the previous copy.");
        }
    }
}

#[events]
impl Events for RoomPresets {
    fn click(&mut self, click: &mut Click) {
        if self.mover.click(&click.target, click.tile) {
            click.cancel();
            return;
        }
        if self
            .importing
            .as_mut()
            .is_some_and(|job| job.choose(&click.target, click.tile))
        {
            click.cancel();
            return;
        }
        if self.pick_copy(&click.target, click.tile) {
            click.cancel();
        }
    }

    fn double_click(&mut self, click: &mut DoubleClick) {
        if self.mover.capturing() && !matches!(click.target, Target::Window) {
            click.cancel();
            return;
        }
        if self
            .importing
            .as_mut()
            .is_some_and(|job| job.choose(&click.target, click.tile))
        {
            click.cancel();
            return;
        }
        if self.pick_copy(&click.target, click.tile) {
            click.cancel();
        }
    }

    fn key_pressed(&mut self, press: &mut KeyPress) {
        if press.held.is_none() && self.mover.nudge(press.key) {
            press.cancel();
            return;
        }
        if press.key == Key::Escape
            && (self.mover.escape()
                || self.picker.take().is_some()
                || self.importing.as_mut().is_some_and(|job| job.escape()))
        {
            press.cancel();
        }
    }

    #[packets(
        Incoming::HeightMap,
        Incoming::HeightMapUpdate,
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
        self.mover.heights(packet);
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
        self.mover.leave_room();
        self.prepared = None;
        self.club.forget_usage();
        self.library.requested = None;
        if let Some(mut job) = self.importing.take() {
            job.clear_ghosts();
            self.club.cancel();
            self.notice("Paste closed. Check any placed items and the stack tile.");
        }
        self.picker = None;
        self.data.clear();
        self.stop("Copy cancelled because you left the room.");
    }

    fn furni_removed(&mut self, removed: &FurniRemoved) {
        self.mover.invalidate();
        if let Some(job) = self.importing.as_mut() {
            job.removed(&removed.furni)
        }
        if !removed.furni.id.on_wall {
            self.data.remove(&removed.furni.id.number);
            if self.affects_export(&removed.furni) {
                self.stop("Floor furniture was removed. Restart for a complete copy.");
            }
        }
    }

    fn furni_added(&mut self, added: &FurniAdded) {
        self.mover.invalidate();
        if let Some(job) = self.importing.as_mut() {
            job.added(&added.furni)
        }
        if !added.furni.id.on_wall && self.affects_export(&added.furni) {
            self.stop("Floor furniture was added. Restart for a complete copy.")
        }
    }

    fn furni_moved(&mut self, moved: &FurniMoved) {
        self.mover.invalidate();
        if let Some(job) = self.importing.as_mut() {
            job.moved(&moved.furni)
        }
    }

    fn furni_changed(&mut self, _: &FurniChanged) {
        self.mover.invalidate();
    }

    fn furni_gone(&mut self, gone: &FurniGone) {
        if let Some(job) = self.importing.as_mut() {
            job.gone(&gone.furni)
        }
    }
}

#[actions]
impl RoomPresets {
    /// Adjust the paste preview, e.g. :ghoststyle 60 cyan or :ghoststyle off.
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

    #[settings]
    fn settings(&mut self, ui: &mut Ui) {
        self.preferences(ui)
    }

    /// Open a save, optionally at a specific tile.
    #[command("importpreset")]
    fn import_preset(&mut self, words: String) {
        if !self.enter_layouts() {
            return;
        }
        if let Err(why) = self.open_import(&words) {
            self.notice(why)
        }
        Self::PANEL.open();
    }

    #[overlay]
    fn area_preview(&mut self, over: &mut Overlay) {
        self.mover.draw(over);
        if let Some(job) = self.importing.as_mut() {
            job.draw(over)
        }
        if let Some(picker) = self.picker {
            picker.draw(over)
        }
    }

    /// Copy the stack you click and preview a duplicate.
    #[command("dupetile")]
    fn dupe_tile(&mut self) {
        self.duplicate_picker(Duplicate::Tile);
    }

    /// Pick two corners and preview a duplicate.
    #[command("dupearea")]
    fn dupe_area(&mut self) {
        self.duplicate_picker(Duplicate::Area);
    }

    /// Open the last copy directly in the paste preview.
    #[command("lastcopy")]
    fn last_copy(&mut self) {
        if !self.enter_layouts() {
            return;
        }
        if !self.layout_running() && !self.latest.is_empty() {
            self.clear_paste_preview();
            if let Err(why) = self.preview_last() {
                self.notice(why);
            }
        } else if self.latest.is_empty() {
            self.notice("Copy a tile or area first.");
        }
        Self::PANEL.open();
    }

    /// Open Copy to save furniture and WIRED.
    #[command("copy")]
    fn copy_command(&mut self) {
        if !self.enter_layouts() {
            return;
        }
        if !self.layout_running() {
            self.clear_paste_preview();
            self.next_tab = Some("Copy");
        }
        Self::PANEL.open();
    }

    /// Select and move furniture with a local preview.
    #[command("move")]
    fn move_command(&mut self) {
        Self::TOOLBOX.close();
        if self.layout_running() {
            Chat.notice("Finish the current copy or paste first.");
            Self::PANEL.open();
            return;
        }
        self.picker = None;
        self.clear_paste_preview();
        self.library.requested = None;
        self.next_tab = None;
        Self::PANEL.close();
        Self::MOVE_WINDOW.open();
    }

    /// Choose a building tool.
    #[command("build")]
    fn build_command(&mut self) {
        Self::TOOLBOX.open();
    }

    /// Cancel a preview or stop moving after the current item.
    #[command("abortmove")]
    fn abort_move(&mut self) {
        self.mover.cancel();
    }

    /// Choose a building tool.
    #[window("Building Tools", width = 318)]
    fn toolbox(&mut self, ui: &mut Ui) {
        if self.mover.running() || self.layout_running() {
            let (action, window) = if self.mover.running() {
                ("View move", Self::MOVE_WINDOW)
            } else if self.importing.is_some() {
                ("View paste", Self::PANEL)
            } else {
                ("View copy", Self::PANEL)
            };
            ui.text("A job is in progress.").bold();
            if ui.button(action).clicked() {
                Self::TOOLBOX.close();
                window.open();
            }
            return;
        }
        ui.title("Duplicate");
        self.duplicate_buttons(ui);
        ui.text("Choose the original, then preview your copy.")
            .small();
        ui.title("Quick move");
        ui.grid(3, |ui| {
            for (name, mode) in [
                ("Item", mover::Quick::Item),
                ("Stack", mover::Quick::Stack),
                ("Area", mover::Quick::Area),
            ] {
                if ui
                    .button(name)
                    .tip("Start moving after one selection")
                    .clicked()
                {
                    self.move_command();
                    self.mover.quick(mode);
                }
            }
        });
        ui.grid(2, |ui| {
            if ui
                .button("Multi-select")
                .tip("Combine items, stacks and areas")
                .clicked()
            {
                self.move_command();
                self.mover.edit_selection(false);
            }
            if ui
                .button("Class filter")
                .tip("Include or exclude furniture by class")
                .clicked()
            {
                self.move_command();
                self.mover.edit_selection(true);
            }
        });
        ui.title("Copy & Paste");
        ui.grid(3, |ui| {
            if ui.button("Copy").tip("Save a room or selection").clicked() {
                self.copy_command();
            }
            if ui
                .button("Paste")
                .tip("Browse saves or paste JSON")
                .clicked()
            {
                self.paste_command(String::new());
            }
            let available = !self.latest.is_empty();
            ui.enabled(available, |ui| {
                if ui
                    .button("Last copy")
                    .tip("Preview your most recent copy")
                    .clicked()
                    && available
                {
                    self.last_copy();
                }
            });
        });
        ui.grid(2, |ui| {
            if ui
                .button("From clipboard")
                .tip("Preview copied JSON")
                .clicked()
            {
                match library::clipboard() {
                    Ok(choice) => {
                        self.enter_layouts();
                        self.clear_paste_preview();
                        self.picker = None;
                        self.library.requested = None;
                        self.next_tab = Some("Paste");
                        if let Err(why) = self.start_paste(choice) {
                            self.notice(why);
                        }
                        Self::PANEL.open();
                    }
                    Err(why) => self.notice(why),
                }
            }
            if ui.button("Settings").clicked() {
                self.copy_command();
                self.next_tab = Some("Settings");
            }
        });
    }

    /// Reposition floor furniture.
    #[window("Furniture Mover", width = 414)]
    fn move_window(&mut self, ui: &mut Ui) {
        // The plugin manager can open a window directly, without its command.
        if self.layout_running() || self.importing.is_some() || self.picker.is_some() {
            ui.text("Copy & Paste is active.");
            if !self.layout_running() && ui.button("Switch to Move").clicked() {
                self.move_command();
            }
            if ui.link("Back to Copy & Paste").clicked() {
                Self::MOVE_WINDOW.close();
                Self::PANEL.open();
            }
            return;
        }
        self.mover.view(ui);
        if !self.mover.running() && ui.link("All tools").clicked() {
            self.build_command();
        }
    }

    /// Save a room or an area and place saved layouts.
    #[window("Copy & Paste", width = 374)]
    fn panel(&mut self, ui: &mut Ui) {
        if self.mover.running() || self.mover.capturing() {
            ui.text("Furniture Mover is active.");
            if !self.mover.running() && ui.button("Switch to Copy & Paste").clicked() {
                self.copy_command();
            }
            if ui.link("Back to Move").clicked() {
                self.move_command();
            }
            return;
        }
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
                &mut self.club,
                &mut self.source,
                &mut self.ghost_style,
                &mut self.changing_settings,
            ) {
                self.prepared = self.importing.take().and_then(|job| job.into_prepared());
                self.library.invalidate();
                self.next_tab = Some("Paste");
            }
            return;
        }
        if self.snapshot.is_some() {
            ui.text("Checking the room...");
            if ui.button("Cancel copy").clicked() {
                self.stop("Copy cancelled.")
            }
            return;
        }
        if let Some(job) = self.job.as_mut() {
            let layout = &job.layout;
            let total = layout.boxes.len();
            let done = layout.completed;
            ui.title(count(layout.floor_count(), "floor item"));
            ui.progress(
                format!("{done} / {total} WIRED"),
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
                        Chat.notice(format!("Skipped while copying. {reason}"));
                    }
                }
                errors::Action::Wait => {}
            }
            if ui.button("Cancel copy").clicked() {
                self.stop("Copy cancelled.")
            }
            return;
        }
        if let Some(tab) = self.next_tab.take() {
            ui.open_tab(tab);
        }
        ui.tab("Copy", |ui| {
            self.library.invalidate();
            self.copy_view(ui);
        });
        ui.tab("Paste", |ui| {
            self.picker = None;
            if let Some(choice) = self.library.view(ui, &self.latest, &self.last)
                && let Err(why) = choice.and_then(|choice| self.start_paste(choice))
            {
                self.notice(why);
            }
        });
        ui.tab("Settings", |ui| {
            self.picker = None;
            self.library.invalidate();
            self.preferences(ui);
        });
        if ui.link("All tools").clicked() {
            self.build_command();
        }
    }

    /// Show saved layouts or preview one at a tile. Example :paste desk 4 3.
    #[command("paste")]
    fn paste_command(&mut self, words: String) {
        self.import_preset(words);
    }

    /// Open Copy & Paste.
    #[command("presets")]
    fn open_panel(&mut self) {
        if self.enter_layouts() {
            Self::PANEL.open();
        }
    }

    /// Save a room.
    #[command("copyall")]
    fn copy_all(&mut self) {
        self.export_room();
    }

    /// Choose an area or give both corners, e.g. :copyarea 1 2 3 4.
    #[command("copyarea")]
    fn copy_area(&mut self, words: String) {
        self.export_area(words);
    }

    /// Save all floor furniture and WIRED in the current room.
    #[command("exportall")]
    fn export_all(&mut self) {
        self.export_room()
    }

    /// Copy the current room with its WIRED settings.
    #[command("exportroom")]
    fn export_room(&mut self) {
        if let Err(why) = self.start(None) {
            self.notice(why)
        }
    }

    /// Copy the area between two corners.
    #[command("exportarea")]
    fn export_area(&mut self, words: String) {
        if words.trim().is_empty() {
            if self.enter_layouts() {
                self.select_area();
                Self::PANEL.open();
            }
        } else if let Err(why) = Area::parse(&words).and_then(|area| self.start(Some(area))) {
            self.notice(why)
        }
    }

    #[every(Duration::from_millis(200))]
    fn advance(&mut self) {
        self.mover.tick();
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
            self.stop("Room or editing rights changed. Copy cancelled.");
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
                    Chat.notice(format!("Skipped while copying. {reason}"));
                } else if let Some(reason) = &job.paused {
                    let message = format!("Copy paused. {reason} Open :copy for options.");
                    self.notice(message);
                }
            }
        }
    }
}
