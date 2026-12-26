use super::*;
use plugins::api::Scenery;
use plugins::overlay::Drawing;
use plugins::testing::Client;
use serde_json::{Value, json};

#[path = "partial_tests.rs"]
mod partial_tests;
#[path = "repeat_tests.rs"]
mod repeat_tests;
#[path = "trigger_tests.rs"]
mod trigger_tests;

fn room(json: Value, classes: &[&str]) -> Client<RoomPresets> {
    // Most fixtures exercise placement without a helper. The default spare
    // and existing-tile paths have separate end-to-end cases.
    let mut c = Client::with(RoomPresets {
        stacking: supply::NATURAL.into(),
        ..Default::default()
    });
    c.room_is_mine();
    c.when(|| Wired.can_edit(), true);
    c.when(|| Camera.zoom(), Zoom::Normal);
    c.when(|| Camera.is_mirrored(), false);
    c.when(
        || Me.about(),
        Some(Myself {
            id: 42,
            ..Default::default()
        }),
    );
    mock_preview(&mut c, &json, (3, 4), 0.0);
    c.when(|| Clipboard.read(), Some(json.to_string()));
    c.when(
        || Inventory.furni(),
        classes
            .iter()
            .enumerate()
            .map(|(i, name)| owned(-(i as i32) - 1, name))
            .collect(),
    );
    c
}

fn owned(id: i32, code: &str) -> OwnedFurni {
    OwnedFurni {
        id,
        class: FurniClass {
            code: code.into(),
            width: 1,
            length: 1,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn placed(c: &mut Client<RoomPresets>, owned: OwnedFurni, id: i32, tile: (i32, i32)) {
    let f = Furni {
        id: id.into(),
        tile: Some(tile.into()),
        owner_id: 42,
        class: owned.class.clone(),
        ..Default::default()
    };
    c.when(|| Furniture.with_id(f.id), Some(f.clone()));
    c.happens(FurniAdded { furni: f });
    c.happens(FurniGone { furni: owned });
}

fn lamp() -> Value {
    json!({"furni":[{"id":1,"className":"lamp","rotation":0,"location":{"x":0,"y":0,"z":0}}]})
}

fn load(c: &mut Client<RoomPresets>) {
    c.open(RoomPresets::PANEL)
        .tab("Paste")
        .click("From clipboard");
    c.wait(Duration::from_secs(3));
}

// The SDK mock treats show() as a question. Give the expected initial ghost
// an ID, then check changes and removals against that exact ID.
fn given_lamp(
    c: &mut Client<RoomPresets>,
    id: u32,
    tile: (i32, i32),
    dir: Direction,
    state: i32,
    z: f32,
) -> Ghost {
    let ghost = Ghost::new("lamp", tile)
        .direction(dir)
        .state(state)
        .height(z);
    c.when(|| ghost.clone().paint(cyan(78)).show(), GhostId(id));
    ghost
}

pub(crate) fn mock_preview(
    c: &mut Client<RoomPresets>,
    json: &Value,
    origin: (i32, i32),
    base: f32,
) {
    let Ok(items) = serde_json::from_value::<Vec<preset::Place>>(json["furni"].clone()) else {
        return;
    };
    if items.len() >= 200 {
        return;
    }
    for (i, item) in items.iter().enumerate() {
        let Some(&direction) = Direction::ALL.get(item.rotation as usize) else {
            continue;
        };
        let tile = (origin.0 + item.location.x, origin.1 + item.location.y);
        let ghost = Ghost::new(&item.class_name, tile)
            .direction(direction)
            .state(item.preview_state())
            .height(base + item.location.z)
            .paint(cyan(78));
        c.when(|| ghost.show(), GhostId(1000 + i as u32));
    }
}

fn changes(c: &Client<RoomPresets>) -> usize {
    c.done()
        .iter()
        .filter(|v| v.contains("Scenery.change_ghost("))
        .count()
}

fn removals(c: &Client<RoomPresets>) -> usize {
    assert!(!c.did(|| Scenery.remove_ghosts()));
    c.done()
        .iter()
        .filter(|v| v.contains("Scenery.remove_ghost("))
        .count()
}

fn cyan(percent: u8) -> Paint {
    Paint::new()
        .opacity(percent)
        .outline(Color::rgb(73, 226, 243))
}

fn changed(c: &Client<RoomPresets>, id: u32, ghost: &Ghost, paint: Paint) -> bool {
    c.did(|| GhostId(id).change(&ghost.clone().paint(paint)))
}

fn no_live_changes(c: &Client<RoomPresets>) {
    assert!(!c.done().iter().any(|v| v.contains("place_at")
        || v.contains("Packets.send")
        || v.contains("Chat.say")
        || v.contains("Furniture.move_to")));
}

#[test]
fn pinned_ghost_style_controls_refresh_labels_and_do_not_recreate_furniture() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    c.when(|| Room.floor_height((3, 4)), Some(2.5));
    let g501 = given_lamp(&mut c, 501, (3, 4), Direction::North, 0, 2.5);
    load(&mut c);
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(Duration::from_secs(1));
    given_lamp(&mut c, 502, (3, 4), Direction::North, 0, 2.5);
    c.open(RoomPresets::PANEL)
        .click("Preview options")
        .toggle("Show heights");
    assert!(c.draws("2.5"));
    c.forget();
    c.open(RoomPresets::PANEL).toggle("Show ghosts");
    c.wait(Duration::from_secs(1));
    assert!(changed(&c, 501, &g501, Paint::new().hide()));
    assert!(!c.draws("2.5"));
    assert!(c.draws("Start (3, 4)"));
    c.open(RoomPresets::PANEL).toggle("Show ghosts");
    assert!(changed(&c, 501, &g501, cyan(78)));
    assert!(c.draws("2.5"));
    c.open(RoomPresets::PANEL).slide("Opacity (%)", 35);
    assert!(changed(&c, 501, &g501, cyan(35)));
    c.open(RoomPresets::PANEL).slide("Opacity (%)", 0);
    assert!(!c.draws("2.5"));
    c.command(":ghoststyle 65 plain");
    assert!(changed(&c, 501, &g501, Paint::new().opacity(65)));
    assert!(c.draws("2.5"));
    c.command(":ghoststyle reset");
    assert!(changed(&c, 501, &g501, cyan(78)));
    c.wait(Duration::from_secs(2));
    assert_eq!(changes(&c), 6);
    assert_eq!(removals(&c), 0);
    assert!(!changed(&c, 502, &g501, cyan(78)));
    no_live_changes(&c);
}

#[test]
fn hovering_another_floor_updates_the_same_ids_and_preserves_layer_offsets() {
    let mut c = room(
        json!({"furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0,"z":0}},
            {"id":2,"className":"lamp","location":{"x":0,"y":0,"z":1}}
        ]}),
        &["lamp", "lamp"],
    );
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    load(&mut c);
    assert!(c.draws("Start (3, 4)"));
    c.forget();
    c.when(|| Pointer.tile(), Some((4, 4).into()));
    c.when(|| Room.floor_height((4, 4)), Some(2.5));
    c.wait(Duration::from_secs(2));
    assert!(c.draws("Start (4, 4)"));
    for (id, z) in [(1000, 2.5), (1001, 3.5)] {
        let expected = Ghost::new("lamp", (4, 4))
            .direction(Direction::North)
            .height(z);
        assert!(changed(&c, id, &expected, cyan(78)));
    }
    assert_eq!(changes(&c), 2);
    assert_eq!(removals(&c), 0);
    no_live_changes(&c);
}

#[test]
fn native_preview_uses_lowest_floor_saved_rotation_and_state_even_under_a_stack() {
    let mut c = room(
        json!({"furni":[
            {"id":1,"className":"lamp","rotation":2,"state":"3","location":{"x":1,"y":0,"z":1.25}},
            {"id":2,"className":"lamp","rotation":6,"state":"1","location":{"x":1,"y":0,"z":3.5}}
        ]}),
        &["lamp", "lamp"],
    );
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    c.when(|| Room.floor_height((3, 4)), Some(2.0));
    c.when(|| Room.floor_height((4, 4)), Some(3.0));
    c.when(|| Room.height((4, 4)), Some(6.0));
    let g401 = given_lamp(&mut c, 401, (4, 4), Direction::East, 3, 3.25);
    let g402 = given_lamp(&mut c, 402, (4, 4), Direction::West, 1, 5.5);
    load(&mut c);
    assert!(
        !c.drawn()
            .iter()
            .any(|m| matches!(m.drawing, Drawing::Image(_)))
    );
    assert!(!c.draws("3.25"));
    c.open(RoomPresets::PANEL)
        .click("Preview options")
        .toggle("Show heights");
    assert!(c.draws("3.25") && c.draws("5.5"));
    let offsets = |c: &mut Client<RoomPresets>| {
        c.drawn()
            .into_iter()
            .filter(|m| {
                m.at == Anchor::Tile((4, 4).into()) && matches!(m.drawing, Drawing::Text { .. })
            })
            .map(|m| m.down)
            .collect::<Vec<_>>()
    };
    assert_eq!(offsets(&mut c), [29, 101]);
    c.when(|| Camera.zoom(), Zoom::Half);
    assert_eq!(offsets(&mut c), [21, 57]);
    c.when(|| Camera.is_mirrored(), true);
    assert_eq!(offsets(&mut c), [5, -31]);
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(Duration::from_secs(1));
    assert_eq!(changes(&c), 0);
    assert!(
        !c.done()
            .iter()
            .any(|v| v.contains("place_at") || v.contains("Packets.send"))
    );
    c.open(RoomPresets::PANEL).toggle("Flat preview");
    c.wait(Duration::from_millis(400));
    assert_eq!(removals(&c), 0);
    let lamp = Ghost::new("lamp", (4, 4));
    assert!(changed(
        &c,
        401,
        &lamp.clone().direction(Direction::East).state(3),
        cyan(78)
    ));
    assert!(changed(
        &c,
        402,
        &lamp.direction(Direction::West).state(1),
        cyan(78)
    ));
    assert!(!c.draws("3.25"));
    c.forget();
    c.open(RoomPresets::PANEL).toggle("Flat preview");
    c.wait(Duration::from_millis(400));
    assert!(changed(&c, 401, &g401, cyan(78)));
    assert!(changed(&c, 402, &g402, cyan(78)));
    c.forget();
    c.press(Key::Escape);
    assert_eq!(removals(&c), 2);
}

#[test]
fn close_layers_keep_their_saved_height_and_share_one_label() {
    let mut c = room(
        json!({"furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0,"z":0}},
            {"id":2,"className":"lamp","location":{"x":0,"y":0,"z":0.1}}
        ]}),
        &["lamp", "lamp"],
    );
    c.when(|| Pointer.tile(), Some((1, 1).into()));
    c.when(|| Room.height((1, 1)), Some(0.0));
    given_lamp(&mut c, 301, (1, 1), Direction::North, 0, 0.0);
    given_lamp(&mut c, 302, (1, 1), Direction::North, 0, 0.1);
    load(&mut c);
    c.open(RoomPresets::PANEL)
        .click("Preview options")
        .toggle("Show heights");
    let at = Anchor::Tile((1, 1).into());
    assert_eq!(
        c.drawn()
            .iter()
            .filter(|m| m.at == at && matches!(m.drawing, Drawing::Text { .. }))
            .count(),
        1
    );
    c.forget();
    assert_eq!(removals(&c), 0);
    c.press(Key::Escape);
    assert!(c.did(|| GhostId(301).remove()) && c.did(|| GhostId(302).remove()));
    assert_eq!(changes(&c), 0);
}

#[test]
fn ghost_cutoff_is_strict_and_counts_stacked_items_not_unique_tiles() {
    for (count, expected) in [(199, 199), (200, 0), (201, 0)] {
        let rows: Vec<_> = (1..=count)
            .map(|id| {
                json!({
                    "id":id,"className":"lamp","rotation":2,"state":"3",
                    "location":{"x":1,"y":0,"z":(id-1) as f32 * 0.1}
                })
            })
            .collect();
        let mut c = room(json!({"furni":rows}), &vec!["lamp"; count]);
        c.when(|| Pointer.tile(), Some((3, 4).into()));
        c.when(|| Room.height((4, 4)), Some(0.0));
        load(&mut c);
        assert_eq!(
            c.open(RoomPresets::PANEL).shows("Preview options"),
            count < 200
        );
        c.wait(Duration::from_secs(2));
        c.command(":ghoststyle 40 plain");
        let drawn = changes(&c);
        assert_eq!(drawn, expected, "rendered count for {count} items");
        assert!(c.draws("Start (3, 4)"));
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(Duration::from_secs(1));
        assert_eq!(changes(&c), expected);
        c.press(Key::Escape);
        assert!(!c.draws("Start"));
        assert_eq!(removals(&c), expected);
        assert!(!c.done().iter().any(|v| v.contains("place_at")));
    }
}

#[test]
fn typed_coordinates_preview_and_editing_clears_the_old_destination() {
    let mut c = room(lamp(), &["lamp"]);
    given_lamp(&mut c, 801, (5, 2), Direction::North, 0, 0.0);
    load(&mut c);
    c.open(RoomPresets::PANEL)
        .write("X", "5")
        .write("Y", "2")
        .click("Preview here");
    c.wait(Duration::from_secs(1));
    assert!(c.draws("Start (5, 2)"));
    let ready = c.open(RoomPresets::PANEL).story();
    assert!(ready.contains("Paste here"), "{ready}");
    c.open(RoomPresets::PANEL)
        .write("X", "-1")
        .click("Preview here");
    let error = c.open(RoomPresets::PANEL).story();
    assert!(
        error.contains("whole numbers") && !error.contains("Paste here"),
        "{error}"
    );
    assert!(c.did(|| GhostId(801).remove()));
    given_lamp(&mut c, 804, (0, 0), Direction::North, 0, 0.0);
    c.open(RoomPresets::PANEL)
        .write("X", "0")
        .write("Y", "0")
        .click("Preview here");
    c.wait(Duration::from_secs(1));
    assert!(c.draws("Start (0, 0)"));
    assert!(c.open(RoomPresets::PANEL).shows("Starting tile (0, 0)"));
    assert!(!c.did(|| Inventory.place_at(-1, (0, 0))));
    c.forget();
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    assert!(c.did(|| GhostId(804).remove()));
    c.when(|| Room.height((0, 0)), Some(0.0));
    c.wait(Duration::from_millis(400));
    assert!(c.did(|| Inventory.place_at(-1, (0, 0))));
}

#[test]
fn command_accepts_filename_or_picker_and_can_move_an_open_preview() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Storage.names(), vec!["saved.json".to_owned()]);
    c.when(
        || Storage.read_bytes("saved.json"),
        Some(lamp().to_string().into_bytes()),
    );
    c.command(":importpreset saved.json 3 4");
    c.wait(Duration::from_secs(4));
    assert!(c.draws("Start (3, 4)"));
    given_lamp(&mut c, 802, (7, 2), Direction::North, 0, 0.0);
    c.command(":importpreset (7, 2)");
    c.wait(Duration::from_secs(1));
    assert!(c.draws("Start (7, 2)"));
    c.forget();
    c.open(RoomPresets::PANEL).click("Back");
    assert!(c.did(|| GhostId(802).remove()));
    given_lamp(&mut c, 805, (2, 3), Direction::North, 0, 0.0);
    c.command(":importpreset 2 3");
    c.open(RoomPresets::PANEL).click("From clipboard");
    c.wait(Duration::from_secs(3));
    assert!(c.draws("Start (2, 3)"));
    c.forget();
    c.wait(Duration::from_secs(121));
    assert!(c.did(|| GhostId(805).remove()));
    assert!(!c.draws("Start"));
    assert!(!c.done().iter().any(|call| call.contains("place_at")));
}

#[test]
fn ghost_preview_clears_on_invalid_hover_refresh_and_room_exit() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Pointer.tile(), Some((1, 1).into()));
    given_lamp(&mut c, 803, (1, 1), Direction::North, 0, 0.0);
    load(&mut c);
    c.forget();
    c.when(|| Pointer.tile(), Some((2, 2).into()));
    c.when(|| Room.floor_height((2, 2)), None);
    c.wait(Duration::from_secs(1));
    assert!(c.did(|| GhostId(803).remove()));
    assert_eq!(changes(&c), 0);
    c.when(|| Pointer.tile(), Some((1, 1).into()));
    c.wait(Duration::from_secs(1));
    c.forget();
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Prefer inventory");
    assert!(c.did(|| GhostId(803).remove()));
    c.wait(Duration::from_secs(2));
    c.forget();
    c.happens(RoomLeft { id: 1 });
    assert!(c.did(|| GhostId(803).remove()));
}

#[test]
fn import_command_checks_numbers_and_preserves_filename_only_form() {
    assert_eq!(
        preview::command("saved.json").unwrap(),
        ("saved.json", None)
    );
    for words in ["saved 0 3", "saved (0,3)", "saved 0, 3"] {
        assert_eq!(
            preview::command(words).unwrap(),
            ("saved", Some((0, 3).into()))
        );
    }
    for words in [
        "saved -1 4",
        "saved 1",
        "saved 1 4 6",
        "(2,4",
        "7,3,2",
        "999999 3",
    ] {
        assert!(preview::command(words).is_err(), "{words}");
    }
}

#[test]
fn copy_paste_defaults_and_folder_navigation() {
    let mut c = Client::with(RoomPresets::default());
    c.room_is_mine();
    c.when(|| Wired.can_edit(), true);
    c.when(|| Camera.zoom(), Zoom::Normal);
    c.when(|| Camera.is_mirrored(), false);
    assert_eq!(c.plugin().stacking, "Drop a spare");
    assert!(c.plugin().library.keep_links);
    c.when(
        || Inventory.furni(),
        vec![owned(-1, "lamp"), owned(-2, "tile_stackmagic")],
    );
    c.when(
        || Storage.names(),
        vec![
            "Zoo.json".into(),
            "Base.JSON".into(),
            "bc-v1-Com.cache".into(),
            "readme.txt".into(),
        ],
    );
    c.when(
        || Storage.read_bytes("Base.JSON"),
        Some(lamp().to_string().into_bytes()),
    );
    mock_preview(&mut c, &lamp(), (3, 4), 0.0);
    let story = c.open(RoomPresets::PANEL).tab("Paste").story();
    assert!(
        story.find("Base.JSON").unwrap() < story.find("Zoo.json").unwrap(),
        "{story}"
    );
    for unwanted in ["bc-v1", "readme", "preset", "Import", "Export", "•"] {
        assert!(!story.contains(unwanted), "{story}");
    }
    c.open(RoomPresets::PANEL).click("Base.JSON");
    c.wait(Duration::from_secs(3));
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(Duration::from_secs(1));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Stack tile at") && story.contains("Paste here"),
        "{story}"
    );
    assert!(!story.contains("Choose stack tile spot"));
    no_live_changes(&c);
    c.open(RoomPresets::PANEL).click("Back");
    c.when(
        || Storage.names(),
        (0..10)
            .map(|i| format!("area-{i}.json"))
            .collect::<Vec<_>>(),
    );
    let story = c
        .open(RoomPresets::PANEL)
        .click("Refresh list")
        .write("Find a save", "AREA-3")
        .story();
    assert!(
        story.contains("area-3.json") && !story.contains("area-5.json"),
        "{story}"
    );
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", supply::NATURAL);
    assert!(!c.open(RoomPresets::PANEL).shows("Stack tile size"));
}

#[test]
fn settings_persist_on_restart() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic2"]);
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Furniture source", "Prefer inventory")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "2 × 2")
        .tab("Copy");
    c.restart();
    assert_eq!(c.plugin().stack_size, "2 × 2");
    assert_eq!(c.plugin().source, "Prefer inventory");
    assert_eq!(c.plugin().stacking, "Drop a spare");
}

#[test]
fn copy_and_paste_shortcuts_select_the_right_tab_without_a_job() {
    let mut c = room(lamp(), &["lamp"]);
    for (command, label) in [
        (":paste", "Keep outside links"),
        (":copy", "Save whole room"),
        (":paste", "Your saves"),
    ] {
        c.command(command);
        assert!(c.open(RoomPresets::PANEL).shows(label), "{command}");
    }
}

#[test]
fn missing_spare_alternatives_only_change_the_current_paste() {
    for (alternative, next) in [
        ("No tile this time", "Paste here"),
        ("Use room tile", "Select stack tile"),
    ] {
        let mut c = room(lamp(), &["lamp"]);
        c.open(RoomPresets::PANEL)
            .tab("Settings")
            .pick("Stacking", "Drop a spare")
            .tab("Copy");
        load(&mut c);
        c.open(RoomPresets::PANEL).click(alternative);
        c.wait(Duration::from_secs(3));
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(Duration::from_secs(1));
        let story = c.open(RoomPresets::PANEL).story();
        assert!(story.contains(next), "{story}");
        assert_eq!(c.plugin().stacking, "Drop a spare");
        assert!(!c.done().iter().any(|s| s.contains("place_at")));
    }
}

#[test]
fn inventory_only_never_asks_bc_even_with_a_spare_or_after_refresh() {
    let mut c = room(lamp(), &[]);
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "4 × 4")
        .tab("Copy");
    load(&mut c);
    let before = c.open(RoomPresets::PANEL).story();
    assert!(before.contains("1 × lamp") && before.contains("4 × 4 stack tile"));
    assert!(!before.contains("tile_stackmagic"));
    c.when(|| Inventory.furni(), vec![owned(-40, "lamp")]);
    c.open(RoomPresets::PANEL).click("Check again");
    c.wait(Duration::from_secs(3));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("4 × 4 stack tile") && story.contains("Using inventory only"),
        "{story}"
    );
    assert!(!story.contains("1 × lamp"), "{story}");
    assert!(!c.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
    assert!(!c.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
    assert!(!c.done().iter().any(|call| call.contains("Packets.send")));
}

#[test]
fn switching_from_club_to_inventory_cancels_the_scan_and_ignores_late_replies() {
    let mut c = room(lamp(), &[]);
    load(&mut c);
    c.forget();
    c.when(|| Inventory.is_loaded(Belongings::Furni), false);
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Builders' Club only");
    c.wait(Duration::from_secs(2));
    assert!(c.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
    c.forget();
    c.when(|| Inventory.is_loaded(Belongings::Furni), true);
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Inventory only");
    let mut packet = PacketIn::new(Incoming::CatalogIndex, vec![]);
    packet.write((
        (true, 0, 27, "warehouse", "", vec![1001], 0),
        false,
        "BUILDERS_CLUB",
    ));
    c.happens(packet);
    c.wait(Duration::from_secs(9));
    c.open(RoomPresets::PANEL).click("Check again");
    c.wait(Duration::from_secs(2));
    assert!(!c.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
    assert!(!c.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
    assert!(!c.did(|| Outgoing::GetCatalogPage.send((27, -1_i32, "BUILDERS_CLUB"))));
    assert!(!c.done().iter().any(|call| call.contains("Packets.send")));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Using inventory only") && !story.contains("timed out"),
        "{story}"
    );
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Prefer inventory");
    c.wait(Duration::from_secs(2));
    assert!(c.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
    assert!(c.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
}

#[test]
fn club_outage_falls_back_to_inventory_only_when_permitted() {
    for (mode, fallback) in [
        ("Prefer Builders' Club", true),
        ("Builders' Club only", false),
    ] {
        let mut c = room(lamp(), &["lamp"]);
        c.open(RoomPresets::PANEL)
            .tab("Settings")
            .pick("Furniture source", mode)
            .tab("Copy");
        load(&mut c);
        c.wait(Duration::from_secs(8));
        assert_eq!(c.click_tile((3, 4)).is_cancelled(), fallback, "{mode}");
        c.wait(Duration::from_secs(1));
        let story = c.open(RoomPresets::PANEL).story();
        assert_eq!(story.contains("Paste here"), fallback, "{story}");
        assert!(!c.did(|| Inventory.place_at(-1, (3, 4))));
    }
}

#[test]
fn snapshot_offsets_can_extend_beyond_the_preset_but_must_land_in_the_room() {
    let fixture = json!({
        "furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0}},
            {"id":2,"className":"wf_act_match_to_sshot","location":{"x":1,"y":0}}
        ],
        "wired":{"effects":[{"wiredId":2,"items":[1]}]},
        "bindings":[{"wiredId":2,"furniId":1,"location":{"x":-2,"y":0}}]
    });
    let mut c = room(fixture.clone(), &["lamp", "wf_act_match_to_sshot"]);
    mock_preview(&mut c, &fixture, (2, 2), 0.0);
    load(&mut c);
    assert!(c.click_tile((1, 2)).is_cancelled());
    c.wait(Duration::from_secs(1));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Snapshot position") && !story.contains("Paste here"),
        "{story}"
    );
    assert!(c.click_tile((2, 2)).is_cancelled());
    c.wait(Duration::from_secs(1));
    assert!(c.open(RoomPresets::PANEL).story().contains("Paste here"));
}

#[test]
fn all_six_stack_tile_sizes_use_the_corresponding_item() {
    let expected = [(1, 1), (2, 1), (2, 2), (4, 4), (6, 6), (8, 8)];
    for ((label, code), size) in supply::SIZES.into_iter().zip(expected) {
        let opts = supply::Options::from_settings("Inventory only", "Drop a spare", label);
        assert_eq!(opts.spare(), Some(code));
        assert_eq!(placement::stack_size(code), Some(size));
        assert_eq!(opts.stack_label(), label);
    }
}

#[test]
fn paste_reuses_the_tile_across_heights_and_positions_and_returns_once() {
    let panel = RoomPresets::PANEL;
    let tick = Duration::from_secs(1);
    for stop in [false, true] {
        let preset = json!({"furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0,"z":1}},
            {"id":2,"className":"lamp","location":{"x":0,"y":0,"z":1.5}},
            {"id":3,"className":"lamp","location":{"x":1,"y":0,"z":2}}
        ]});
        let mut c = room(preset, &["lamp", "lamp", "lamp"]);
        let home = (1, 1);
        let a = (3, 4);
        let b = (4, 4);
        let mut tile = Furni {
            id: 77.into(),
            tile: Some(home.into()),
            owner_id: 42,
            height: 0.25,
            class: owned(-7, "tile_stackmagic").class,
            ..Default::default()
        };
        let id = tile.id;
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        for at in [a, b] {
            c.when(|| Room.height(at), Some(0.));
        }
        c.open(panel)
            .tab("Settings")
            .pick("Stacking", "Use a stack tile in the room")
            .tab("Copy");
        load(&mut c);
        c.click_tile(a);
        c.wait(tick);
        c.happens(Click::new(
            Target::Furni(tile.clone()),
            Some(home.into()),
            Held::default(),
        ));
        c.open(panel).click("Paste here");
        c.wait(tick);
        for (i, (dest, cm)) in [(a, 100), (a, 150), (b, 200)].into_iter().enumerate() {
            let strip = i as i32 - 3;
            if tile.tile != Some(dest.into()) {
                assert!(
                    c.did(|| Furniture.move_to(id, dest, Direction::North)),
                    "{}",
                    c.open(panel).story()
                );
                tile.tile = Some(dest.into());
                c.when(|| Furniture.with_id(id), Some(tile.clone()));
                c.wait(tick);
            }
            assert!(!c.did(|| Furniture.move_to(id, home, Direction::North)));
            assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((77i32, cm))));
            assert!(!c.did(|| Inventory.place_at(strip, dest)));
            tile.height = cm as f32 / 100.;
            c.when(|| Furniture.with_id(id), Some(tile.clone()));
            c.wait(tick);
            assert!(
                c.did(|| Inventory.place_at(strip, dest)),
                "{}",
                c.open(panel).story()
            );
            let f = Furni {
                id: (100 + i as i32).into(),
                tile: Some(dest.into()),
                height: tile.height,
                owner_id: 42,
                class: owned(strip, "lamp").class,
                ..Default::default()
            };
            c.when(|| Furniture.with_id(f.id), Some(f.clone()));
            c.happens(FurniAdded { furni: f });
            c.happens(FurniGone {
                furni: owned(strip, "lamp"),
            });
            if stop {
                // Stop during the handoff, before the next task is created.
                c.wait(Duration::from_millis(200));
                assert!(!c.did(|| Furniture.move_to(id, home, Direction::North)));
                c.open(panel).click("Stop pasting");
                break;
            }
            c.wait(tick);
        }
        assert!(c.did(|| Furniture.move_to(id, home, Direction::North)));
        tile.tile = Some(home.into());
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        c.wait(tick);
        assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((77i32, 25i32))));
        tile.height = 0.25;
        c.when(|| Furniture.with_id(id), Some(tile));
        c.wait(tick);
        assert!(c.open(panel).shows(if stop {
            "Paste stopped"
        } else {
            "Paste complete"
        }));
        assert_eq!(
            c.done()
                .iter()
                .filter(|s| s.contains("Furniture.move_to"))
                .count(),
            if stop { 2 } else { 3 }
        );
        assert_eq!(
            c.done().iter().filter(|s| s.contains("place_at")).count(),
            if stop { 1 } else { 3 }
        );
        assert!(!c.did(|| Furniture.pick_up(id)));
    }
}

#[test]
fn spare_uses_a_separate_inventory_id_and_is_returned() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic2"]);
    mock_preview(&mut c, &lamp(), (5, 5), 0.0);
    c.open(RoomPresets::PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "2 × 2")
        .tab("Copy");
    for x in 0..=7 {
        for y in 0..=7 {
            c.when(|| Room.height((x, y)), Some(0.0))
        }
    }
    load(&mut c);
    assert!(c.click_tile((5, 5)).is_cancelled());
    c.wait(Duration::from_secs(1));
    // A flat rug covers the automatically chosen spot before the click.
    let panel = c.open(RoomPresets::PANEL).story();
    assert!(
        panel.contains("Paste here") && !panel.contains("Choose stack tile spot"),
        "{panel}"
    );
    let mut rug = owned(-8, "rug").class;
    rug.width = 12;
    rug.length = 12;
    c.when(
        || Furniture.all(),
        vec![Furni {
            id: 121.into(),
            class: rug,
            tile: Some((0, 0).into()),
            ..Default::default()
        }],
    );
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    no_live_changes(&c);
    c.when(|| Furniture.all(), Vec::new());
    // Its upper-right edge overlaps the layout, so it must remain in pick mode.
    assert!(c.click_tile((4, 4)).is_cancelled());
    assert!(
        c.open(RoomPresets::PANEL)
            .shows("Select where to drop the stack tile")
    );
    assert!(c.click_tile((1, 1)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(!c.did(|| Inventory.place_at(-2, (1, 1))));
    assert!(c.question().is_none());
    c.wait(Duration::from_millis(400));
    assert!(c.did(|| Inventory.place_at(-2, (1, 1))));
    placed(&mut c, owned(-2, "tile_stackmagic2"), 81, (1, 1));
    c.wait(Duration::from_secs(1));
    assert!(c.did(|| Inventory.place_at(-1, (5, 5))));
    placed(&mut c, owned(-1, "lamp"), 91, (5, 5));
    c.wait(Duration::from_secs(1));
    assert!(c.did(|| Furniture.pick_up(81.into())));
    assert!(!c.did(|| Furniture.pick_up(91.into())));
}

#[test]
fn shortages_and_empty_files_do_not_place_items() {
    for fixture in [lamp(), json!({"furni":[]})] {
        let mut c = room(fixture, &[]);
        load(&mut c);
        assert!(!c.click_tile((3, 4)).is_cancelled());
        assert!(
            !c.done()
                .iter()
                .any(|call| call.contains("place_at") || call.contains("Packets.send"))
        );
    }
}

#[test]
fn skip_only_advances_one_save_and_automatic_skip_keeps_processing() {
    let code = "wf_act_toggle_state";
    let mut c = room(
        json!({
            "furni":(1..=4).map(|id| json!({"id":id,"className":code,"location":{"x":id-1,"y":0}})).collect::<Vec<_>>(),
            "wired":{"effects":(1..=4).map(|id| json!({"wiredId":id})).collect::<Vec<_>>()}
        }),
        &[code; 4],
    );
    let tick = Duration::from_secs(1);
    for x in 3..7 {
        c.when(|| Room.height((x, 4)), Some(0.0));
    }
    load(&mut c);
    c.click_tile((3, 4));
    c.wait(tick);
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    for i in 0..4 {
        c.wait(tick);
        assert!(c.did(|| Inventory.place_at(-4 + i, (3 + i, 4))));
        placed(&mut c, owned(-4 + i, code), 8701 + i, (3 + i, 4));
    }
    c.wait(tick);
    for i in 0..3 {
        let mut reject = PacketIn::new(Incoming::WiredValidationError, vec![]);
        reject.write(("invalid_furni_source_count", 0_i32));
        c.happens(reject);
        c.wait(tick);
        if i < 2 {
            let story = c.open(RoomPresets::PANEL).story();
            assert!(
                story.contains("invalid_furni_source_count")
                    && story.contains(&(8701 + i).to_string()),
                "{story}"
            );
            if i == 0 {
                c.open(RoomPresets::PANEL).click("Skip");
            } else {
                c.open(RoomPresets::PANEL).toggle("Always skip errors");
            }
            c.wait(tick);
        }
    }
    c.happens(PacketIn::new(Incoming::WiredSaveSuccess, vec![]));
    c.wait(tick);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("4 placed")
            && story.contains("1 WIRED saved")
            && story.contains("3 skipped"),
        "{story}"
    );
    for name in ["place_at", "UpdateAction"] {
        assert_eq!(c.done().iter().filter(|v| v.contains(name)).count(), 4);
    }
}

#[test]
fn skipped_drop_does_not_bind_a_late_id_to_another_copy_or_a_wired_selection() {
    let code = "wf_act_toggle_state";
    let mut c = room(
        json!({
            "furni":[
                {"id":1,"className":"lamp","location":{"x":0,"y":0}},
                {"id":2,"className":"lamp","location":{"x":0,"y":0}},
                {"id":3,"className":code,"location":{"x":1,"y":0}}
            ],
            "wired":{"effects":[{"wiredId":3,"items":[1]}]}
        }),
        &["lamp", "lamp", code],
    );
    let tick = Duration::from_secs(1);
    c.when(|| Room.height((3, 4)), Some(0.0));
    c.when(|| Room.height((4, 4)), Some(0.0));
    load(&mut c);
    c.click_tile((3, 4));
    c.wait(tick);
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(Duration::from_secs(20));
    assert!(c.did(|| Inventory.place_at(-2, (3, 4))));
    c.open(RoomPresets::PANEL).toggle("Always skip errors");
    c.wait(tick);
    assert!(!c.did(|| Inventory.place_at(-1, (3, 4))));
    assert!(c.did(|| Inventory.place_at(-3, (4, 4))));
    placed(&mut c, owned(-2, "lamp"), 8410, (3, 4));
    placed(&mut c, owned(-3, code), 8411, (4, 4));
    c.wait(tick);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("1 placed") && story.contains("3 skipped"),
        "{story}"
    );
    assert!(!c.done().iter().any(|v| v.contains("UpdateAction")));
}

fn rejected_variable_save() -> Client<RoomPresets> {
    let var = "wf_var_user";
    let fx = "wf_act_change_var_val";
    let mut c = room(
        json!({"furni":[
        {"id":2,"className":fx,"location":{"x":1,"y":0}},
        {"id":1,"className":var,"location":{"x":0,"y":0}}],
        "wired":{"variables":[{"wiredId":1,"config":"points","variableId":"54"}],
                 "effects":[{"wiredId":2,"variableIds":["54"]}],"variables_map":{"points":"54"}}}),
        &[fx, var],
    );
    c.when(|| Room.height((3, 4)), Some(0.0));
    load(&mut c);
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(Duration::from_secs(1));
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(Duration::from_millis(400));
    placed(&mut c, owned(-2, var), 71330, (3, 4));
    c.wait(Duration::from_secs(1));
    assert!(c.done().iter().any(|call| call.contains("UpdateVariable")));
    let mut reject = PacketIn::new(Incoming::WiredValidationError, Vec::new());
    reject.write(("invalid_furni_source_count", 0_i32));
    c.happens(reject);
    c.wait(Duration::from_secs(2));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("71330") && story.contains("invalid_furni_source_count"),
        "{story}"
    );
    assert!(!c.did(|| Inventory.place_at(-1, (4, 4))));
    c
}

#[test]
fn rejected_variable_save_never_advances_to_the_effect() {
    let mut c = rejected_variable_save();
    c.open(RoomPresets::PANEL).click("Retry");
    c.wait(Duration::from_secs(1));
    assert_eq!(
        c.done()
            .iter()
            .filter(|call| call.contains("UpdateVariable"))
            .count(),
        2
    );
    assert_eq!(
        c.done()
            .iter()
            .filter(|call| call.contains("place_at"))
            .count(),
        1
    );
    c.happens(RoomLeft { id: 1 });
    assert!(c.plugin().importing.is_none());
}

#[test]
fn skipped_variable_cannot_retarget_an_effect_to_an_existing_same_name_variable() {
    let mut c = rejected_variable_save();
    let tick = Duration::from_secs(1);
    c.open(RoomPresets::PANEL).toggle("Always skip errors");
    c.wait(tick);
    assert!(c.did(|| Outgoing::WiredGetAllVariablesDiffs.send(0i32)));
    let mut diff = PacketIn::new(Incoming::WiredAllVariablesDiffs, vec![]);
    diff.write((
        (33_i32, true, 0_i32, 1_i32),
        (42_i32, "777", 0_i32, "points"),
    ));
    diff.body.extend_from_slice(&[0_u8; 18]);
    assert_eq!(
        decode::variable_map(&diff.body).unwrap().variables["points"],
        "777"
    );
    c.happens(diff);
    c.wait(tick);
    assert!(c.did(|| Inventory.place_at(-1, (4, 4))));
    placed(&mut c, owned(-1, "wf_act_change_var_val"), 71331, (4, 4));
    c.wait(tick);
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("2 placed") && story.contains("3 skipped"),
        "{story}"
    );
    assert!(!c.done().iter().any(|v| v.contains("UpdateAction")));
}

#[test]
fn unconfirmed_paste_releases_its_ghosts_and_clicks_when_switching_to_move() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    given_lamp(&mut c, 905, (3, 4), Direction::North, 0, 0.);
    load(&mut c);
    c.command(":build");
    assert!(c.plugin().importing.is_some());
    c.open(RoomPresets::TOOLBOX).click("Move");
    assert!(c.did(|| GhostId(905).remove()));
    assert!(!c.is_open(RoomPresets::PANEL));
    assert!(c.plugin().importing.is_none());
    assert!(c.is_open(RoomPresets::MOVE_WINDOW));
    no_live_changes(&c);
}

#[test]
fn confirmed_paste_keeps_its_progress_window_when_move_is_requested() {
    let mut c = room(lamp(), &["lamp"]);
    load(&mut c);
    c.click_tile((3, 4));
    c.wait(Duration::from_secs(1));
    c.open(RoomPresets::PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.close(RoomPresets::PANEL);
    c.command(":move");
    assert!(!c.is_open(RoomPresets::MOVE_WINDOW));
    assert!(c.is_open(RoomPresets::PANEL));
    assert!(c.plugin().importing.as_ref().unwrap().placing());
    c.command(":build");
    c.open(RoomPresets::TOOLBOX).click("View paste");
    assert!(!c.is_open(RoomPresets::TOOLBOX));
    assert!(c.open(RoomPresets::PANEL).shows("Pasting"));
}
