//! The Paste tab is a view of the plugin's data folder. Nothing is placed
//! until the preview has been checked and the player confirms.
use plugins::prelude::*;

pub struct Library {
    pub keep_links: bool,
    pub requested: Option<Tile>,
    files: Option<Vec<String>>,
    query: String,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            keep_links: true,
            requested: None,
            files: None,
            query: String::new(),
        }
    }
}

fn names() -> Vec<String> {
    let mut files = Storage.names();
    files.retain(|name| name.to_ascii_lowercase().ends_with(".json"));
    files.sort_by_cached_key(|name| name.to_ascii_lowercase());
    files
}

pub fn read(label: &str) -> Result<(String, Vec<u8>), String> {
    let mut name = label.trim().to_owned();
    if !name.to_ascii_lowercase().ends_with(".json") {
        name.push_str(".json");
    }
    let file = names()
        .into_iter()
        .find(|f| f.eq_ignore_ascii_case(&name))
        .ok_or("Save not found. Open Paste to see your saves or use From clipboard.")?;
    let bytes = crate::reader::read_file(&file)
        .ok_or("Can't open this save. Refresh the list and try again.")?;
    Ok((file, bytes))
}

type Choice = Result<(String, Vec<u8>), String>;

impl Library {
    pub fn invalidate(&mut self) {
        self.files = None;
        self.query.clear();
    }

    pub fn view(&mut self, ui: &mut Ui, latest: &[u8], last: &str) -> Option<Choice> {
        let mut selected = None;
        if let Some(tile) = self.requested {
            ui.text(format!("Paste at ({}, {})", tile.x, tile.y)).bold();
        }
        ui.title("Your saves");
        let files = self.files.get_or_insert_with(names);
        if files.len() > 5 || !self.query.is_empty() {
            ui.input("Find a save", &mut self.query)
                .placeholder("Search by name")
                .longest(60);
        }
        if files.is_empty() {
            ui.text("No saves yet. Open Copy to save a room or an area.")
                .small();
        } else {
            let query = self.query.to_ascii_lowercase();
            ui.list((26 * files.len() as u32).clamp(28, 136), |ui| {
                let mut found = false;
                for name in files
                    .iter()
                    .filter(|n| n.to_ascii_lowercase().contains(query.trim()))
                {
                    found = true;
                    ui.id(name, |ui| {
                        if ui.link(name).tip("Open preview").clicked() {
                            selected = Some(read(name));
                        }
                    });
                }
                if !found {
                    ui.text("No matching saves.").small();
                }
            });
        }
        ui.row(|ui| {
            if ui.link("Refresh list").clicked() {
                *files = names();
            }
            if !latest.is_empty()
                && ui
                    .link("Last copy")
                    .tip(if last.is_empty() { "Last copy" } else { last })
                    .clicked()
            {
                selected = Some(Ok((
                    if last.is_empty() {
                        "Last copy".into()
                    } else {
                        last.into()
                    },
                    latest.to_vec(),
                )));
            }
        });
        ui.separator();
        ui.toggle("Keep outside links", &mut self.keep_links);
        ui.text(if self.keep_links {
            "WIRED can still target furniture outside the copied area in the same room."
        } else {
            "Only link furniture in this copy. Use this when pasting in another room."
        })
        .small();
        ui.space(4);
        if ui
            .button("From clipboard")
            .tip("Preview copied JSON")
            .clicked()
        {
            selected = Some(
                Clipboard
                    .read()
                    .filter(|v| !v.trim().is_empty())
                    .map(|v| ("Clipboard".into(), v.into_bytes()))
                    .ok_or_else(|| "Copy the JSON text first.".into()),
            );
        }
        ui.text("Choose a save to preview it. You decide when to paste.")
            .small();
        selected
    }
}
