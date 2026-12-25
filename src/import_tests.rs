use super::*;
use plugins::api::Scenery;
use plugins::overlay::Drawing;
use plugins::testing::Client;
use serde_json::{Value, json};

#[path = "trigger_tests.rs"]
mod trigger_tests;

fn room(json: Value, classes: &[&str]) -> Client<RoomPresets> {
    let mut c = Client::with(RoomPresets::default());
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
        .click("Import preset")
        .click("Paste JSON");
    c.wait(Duration::from_secs(3));
}

// The SDK mock treats calls with a result as questions. Give each expected
// request a distinct handle, then assert the paint written to that handle.
fn given_lamp(
    c: &mut Client<RoomPresets>,
    id: u64,
    tile: (i32, i32),
    dir: Direction,
    state: i32,
    height: Option<f32>,
) {
    c.when(
        || match height {
            Some(z) => Scenery.show_ghost("lamp", (tile.0, tile.1, z), dir, state),
            None => Scenery.show_ghost("lamp", tile, dir, state),
        },
        Some(Ghost { id }),
    );
}

fn paint_count(c: &Client<RoomPresets>) -> usize {
    c.done()
        .iter()
        .filter(|v| v.contains("Scenery.paint("))
        .count()
}

fn cyan(percent: u8) -> Paint {
    Paint::new()
        .opacity(percent)
        .outline(Color::rgb(73, 226, 243))
}

fn painted(c: &Client<RoomPresets>, id: u64, paint: Paint) -> bool {
    c.did(|| Scenery.paint(&Things::Ghost(Ghost { id }), &paint))
}

fn no_live_changes(c: &Client<RoomPresets>) {
    assert!(!c.done().iter().any(|v| v.contains("place_at")
        || v.contains("Packets.send")
        || v.contains("Chat.say")
        || v.contains("Furniture.move_to")));
}

#[test]
fn height_test_is_local_and_changes_the_same_three_ghosts_in_place() {
    let mut c = room(lamp(), &[]);
    let f = Furni {
        id: 25.into(),
        class: owned(-1, "lamp").class,
        tile: Some((4, 4).into()),
        direction: Direction::West,
        state: 3,
        height: 2.25,
        ..Default::default()
    };
    c.when(|| Furniture.under_pointer(), Some(f.clone()));
    for (id, z) in [(101, 3.75), (102, 5.25), (103, 6.75)] {
        given_lamp(&mut c, id, (4, 4), Direction::West, 3, Some(z));
    }
    c.command(":heighttest");
    for id in 101..=103 {
        assert!(painted(&c, id, cyan(78)));
    }
    assert_eq!(paint_count(&c), 3);
    no_live_changes(&c);
    // If any change recreates a ghost, it will now get a different handle.
    for (id, z) in [(201, 3.75), (202, 5.25), (203, 6.75)] {
        given_lamp(&mut c, id, (4, 4), Direction::West, 3, Some(z));
    }
    c.forget();
    c.command(":ghoststyle 60 cyan");
    for id in 101..=103 {
        assert!(painted(&c, id, cyan(60)));
    }
    c.command(":ghoststyle 60 cyan");
    c.command(":ghoststyle 101");
    c.command(":ghoststyle 60 orange");
    c.command(":ghoststyle on extra");
    assert_eq!(paint_count(&c), 3);
    c.command(":ghoststyle off");
    assert!(painted(&c, 102, Paint::new().hide()));
    c.command(":ghoststyle on");
    assert!(painted(&c, 102, cyan(60).show()));
    c.open(RoomPresets::PANEL)
        .toggle("Cyan highlight")
        .slide("Opacity (%)", 83);
    assert!(c.did(|| Scenery.clean(&Things::Ghost(Ghost { id: 101 }))));
    assert!(painted(&c, 101, Paint::new().opacity(83)));
    assert!(!c.did(|| Scenery.remove_ghosts()));
    no_live_changes(&c);
    c.forget();
    c.command(":heighttest");
    assert!(c.did(|| Scenery.remove_ghosts()));
    assert_eq!(paint_count(&c), 0);
    c.when(|| Furniture.under_pointer(), None);
    c.when(|| Furniture.all(), vec![Furni::default(), f]);
    c.command(":heighttest");
    assert!(painted(&c, 201, Paint::new().opacity(83)));
    c.forget();
    c.press(Key::Escape);
    assert!(c.did(|| Scenery.remove_ghosts()));
}

#[test]
fn pinned_ghost_style_controls_refresh_labels_and_do_not_recreate_furniture() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    c.when(|| Room.floor_height((3, 4)), Some(2.5));
    given_lamp(&mut c, 501, (3, 4), Direction::North, 0, Some(2.5));
    load(&mut c);
    assert!(painted(&c, 501, cyan(78)));
    assert!(c.click_tile((3, 4)).is_cancelled());
    c.wait(Duration::from_secs(1));
    given_lamp(&mut c, 502, (3, 4), Direction::North, 0, Some(2.5));
    c.open(RoomPresets::PANEL).toggle("Show heights");
    assert!(c.draws("2.5"));
    c.forget();
    c.open(RoomPresets::PANEL).toggle("Show ghosts");
    c.wait(Duration::from_secs(1));
    assert!(painted(&c, 501, Paint::new().hide()));
    assert!(!c.draws("2.5"));
    assert!(c.draws("Start (3, 4)"));
    c.open(RoomPresets::PANEL).toggle("Show ghosts");
    assert!(painted(&c, 501, cyan(78).show()));
    assert!(c.draws("2.5"));
    c.open(RoomPresets::PANEL).slide("Opacity (%)", 35);
    assert!(painted(&c, 501, cyan(35)));
    c.open(RoomPresets::PANEL).slide("Opacity (%)", 0);
    assert!(!c.draws("2.5"));
    c.command(":ghoststyle 65 plain");
    assert!(c.did(|| Scenery.clean(&Things::Ghost(Ghost { id: 501 }))));
    assert!(painted(&c, 501, Paint::new().opacity(65).show()));
    assert!(c.draws("2.5"));
    c.command(":ghoststyle reset");
    assert!(painted(&c, 501, cyan(78)));
    c.wait(Duration::from_secs(2));
    assert_eq!(paint_count(&c), 6);
    assert!(!c.did(|| Scenery.remove_ghosts()));
    assert!(!painted(&c, 502, cyan(78)));
    no_live_changes(&c);
}

#[test]
fn handle_failure_shows_only_the_outline_and_does_not_retry_on_every_tick() {
    let mut c = room(
        json!({"furni":[
            {"id":1,"className":"lamp","location":{"x":0,"y":0,"z":0}},
            {"id":2,"className":"lamp","location":{"x":0,"y":0,"z":1}}
        ]}),
        &["lamp", "lamp"],
    );
    c.when(|| Pointer.tile(), Some((3, 4).into()));
    given_lamp(&mut c, 501, (3, 4), Direction::North, 0, Some(0.0));
    c.when(
        || Scenery.show_ghost("lamp", (3, 4, 1.0), Direction::North, 0),
        None,
    );
    load(&mut c);
    assert!(c.did(|| Scenery.remove_ghosts()));
    assert_eq!(paint_count(&c), 0);
    assert!(c.draws("Start (3, 4)"));
    assert!(
        c.open(RoomPresets::PANEL)
            .shows("Furniture preview unavailable")
    );
    c.forget();
    c.wait(Duration::from_secs(1));
    assert!(!c.did(|| Scenery.remove_ghosts()));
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
    given_lamp(&mut c, 401, (4, 4), Direction::East, 3, Some(3.25));
    given_lamp(&mut c, 402, (4, 4), Direction::West, 1, Some(5.5));
    given_lamp(&mut c, 403, (4, 4), Direction::West, 1, None);
    given_lamp(&mut c, 404, (4, 4), Direction::East, 3, None);
    load(&mut c);
    assert!(painted(&c, 401, cyan(78)));
    assert!(painted(&c, 402, cyan(78)));
    assert!(
        !c.drawn()
            .iter()
            .any(|m| matches!(m.drawing, Drawing::Image(_)))
    );
    assert!(!c.draws("3.25"));
    c.open(RoomPresets::PANEL).toggle("Show heights");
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
    assert_eq!(paint_count(&c), 2);
    assert!(
        !c.done()
            .iter()
            .any(|v| v.contains("place_at") || v.contains("Packets.send"))
    );
    c.open(RoomPresets::PANEL).toggle("Flat preview");
    c.wait(Duration::from_millis(400));
    assert!(c.did(|| Scenery.remove_ghosts()));
    assert!(painted(&c, 403, cyan(78)));
    assert!(painted(&c, 404, cyan(78)));
    assert!(!c.draws("3.25"));
    c.forget();
    c.open(RoomPresets::PANEL).toggle("Flat preview");
    c.wait(Duration::from_millis(400));
    assert!(painted(&c, 402, cyan(78)));
    c.forget();
    c.press(Key::Escape);
    assert!(c.did(|| Scenery.remove_ghosts()));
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
    given_lamp(&mut c, 301, (1, 1), Direction::North, 0, Some(0.0));
    given_lamp(&mut c, 302, (1, 1), Direction::North, 0, Some(0.1));
    load(&mut c);
    assert!(painted(&c, 301, cyan(78)));
    assert!(painted(&c, 302, cyan(78)));
    c.open(RoomPresets::PANEL).toggle("Show heights");
    let at = Anchor::Tile((1, 1).into());
    assert_eq!(
        c.drawn()
            .iter()
            .filter(|m| m.at == at && matches!(m.drawing, Drawing::Text { .. }))
            .count(),
        1
    );
    c.forget();
    c.command(":heighttest");
    assert!(!c.did(|| Scenery.remove_ghosts()));
    assert_eq!(paint_count(&c), 0);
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
        given_lamp(&mut c, 701, (4, 4), Direction::East, 3, Some(0.0));
        load(&mut c);
        assert_eq!(c.open(RoomPresets::PANEL).shows("Show ghosts"), count < 200);
        c.wait(Duration::from_secs(2));
        let drawn = paint_count(&c);
        assert_eq!(drawn, expected, "rendered count for {count} items");
        assert!(c.draws("Start (3, 4)"));
        assert_eq!(painted(&c, 701, cyan(78)), count < 200);
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(Duration::from_secs(1));
        assert_eq!(paint_count(&c), expected);
        c.press(Key::Escape);
        assert!(!c.draws("Start"));
        assert_eq!(c.did(|| Scenery.remove_ghosts()), count < 200);
        assert!(!c.done().iter().any(|v| v.contains("place_at")));
    }
}

#[test]
fn typed_coordinates_preview_and_editing_clears_the_old_destination() {
    let mut c = room(lamp(), &["lamp"]);
    given_lamp(&mut c, 801, (5, 2), Direction::North, 0, Some(0.0));
    load(&mut c);
    c.open(RoomPresets::PANEL)
        .write("X", "5")
        .write("Y", "2")
        .click("Preview here");
    c.wait(Duration::from_secs(1));
    assert!(painted(&c, 801, cyan(78)));
    assert!(c.draws("Start (5, 2)"));
    let ready = c.open(RoomPresets::PANEL).story();
    assert!(ready.contains("Start import"), "{ready}");
    c.open(RoomPresets::PANEL)
        .write("X", "-1")
        .click("Preview here");
    let error = c.open(RoomPresets::PANEL).story();
    assert!(
        error.contains("whole numbers") && !error.contains("Start import"),
        "{error}"
    );
    assert!(c.did(|| Scenery.remove_ghosts()));
    c.open(RoomPresets::PANEL)
        .write("X", "0")
        .write("Y", "0")
        .click("Preview here");
    c.wait(Duration::from_secs(1));
    assert!(c.draws("Start (0, 0)"));
    c.open(RoomPresets::PANEL).click("Start import");
    assert!(c.question().unwrap().contains("(0, 0)"));
    assert!(!c.did(|| Inventory.place_at(-1, (0, 0))));
    c.forget();
    c.say_yes();
    assert!(c.did(|| Scenery.remove_ghosts()));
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
    given_lamp(&mut c, 802, (7, 2), Direction::North, 0, Some(0.0));
    c.command(":importpreset (7, 2)");
    c.wait(Duration::from_secs(1));
    assert!(c.draws("Start (7, 2)"));
    assert!(painted(&c, 802, cyan(78)));
    c.forget();
    c.open(RoomPresets::PANEL).click("Back to presets");
    assert!(c.did(|| Scenery.remove_ghosts()));
    c.command(":importpreset 2 3");
    c.open(RoomPresets::PANEL).click("Paste JSON");
    c.wait(Duration::from_secs(3));
    assert!(c.draws("Start (2, 3)"));
    c.forget();
    c.wait(Duration::from_secs(121));
    assert!(c.did(|| Scenery.remove_ghosts()));
    assert!(!c.draws("Start"));
    assert!(!c.done().iter().any(|call| call.contains("place_at")));
}

#[test]
fn ghost_preview_clears_on_invalid_hover_refresh_and_room_exit() {
    let mut c = room(lamp(), &["lamp"]);
    c.when(|| Pointer.tile(), Some((1, 1).into()));
    given_lamp(&mut c, 803, (1, 1), Direction::North, 0, Some(0.0));
    load(&mut c);
    assert!(painted(&c, 803, cyan(78)));
    c.forget();
    c.when(|| Pointer.tile(), Some((2, 2).into()));
    c.when(|| Room.floor_height((2, 2)), None);
    c.wait(Duration::from_secs(1));
    assert!(c.did(|| Scenery.remove_ghosts()));
    assert_eq!(paint_count(&c), 0);
    c.when(|| Pointer.tile(), Some((1, 1).into()));
    c.wait(Duration::from_secs(1));
    c.forget();
    c.open(RoomPresets::PANEL)
        .pick("Furniture source", "Prefer inventory");
    assert!(c.did(|| Scenery.remove_ghosts()));
    c.wait(Duration::from_secs(2));
    c.forget();
    c.happens(RoomLeft { id: 1 });
    assert!(c.did(|| Scenery.remove_ghosts()));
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
fn settings_persist_on_restart() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic2"]);
    c.open(RoomPresets::PANEL)
        .click("Settings")
        .pick("Furniture source", "Prefer inventory")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "2 × 2")
        .click("Done");
    c.restart();
    assert_eq!(c.plugin().stack_size, "2 × 2");
    assert_eq!(c.plugin().source, "Prefer inventory");
    assert_eq!(c.plugin().stacking, "Drop a spare");
}

#[test]
fn inventory_only_never_asks_bc_even_with_a_spare_or_after_refresh() {
    let mut c = room(lamp(), &[]);
    c.open(RoomPresets::PANEL)
        .click("Settings")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "4 × 4")
        .click("Done");
    load(&mut c);
    let before = c.open(RoomPresets::PANEL).story();
    assert!(before.contains("1 × lamp") && before.contains("1 × tile_stackmagic4x4"));
    c.when(|| Inventory.furni(), vec![owned(-40, "lamp")]);
    c.open(RoomPresets::PANEL).click("Refresh availability");
    c.wait(Duration::from_secs(3));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("tile_stackmagic4x4") && story.contains("was skipped"),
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
    c.open(RoomPresets::PANEL).click("Refresh availability");
    c.wait(Duration::from_secs(2));
    assert!(!c.did(|| Outgoing::BuildersClubQueryFurniCount.send(())));
    assert!(!c.did(|| Outgoing::GetCatalogIndex.send("BUILDERS_CLUB")));
    assert!(!c.did(|| Outgoing::GetCatalogPage.send((27, -1_i32, "BUILDERS_CLUB"))));
    assert!(!c.done().iter().any(|call| call.contains("Packets.send")));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("was skipped") && !story.contains("timed out"),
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
            .click("Settings")
            .pick("Furniture source", mode)
            .click("Done");
        load(&mut c);
        c.wait(Duration::from_secs(8));
        assert_eq!(c.click_tile((3, 4)).is_cancelled(), fallback, "{mode}");
        c.wait(Duration::from_secs(1));
        let story = c.open(RoomPresets::PANEL).story();
        assert_eq!(story.contains("Start import"), fallback, "{story}");
        assert!(!c.did(|| Inventory.place_at(-1, (3, 4))));
    }
}

#[test]
fn snapshot_offsets_can_extend_beyond_the_preset_but_must_land_in_the_room() {
    let mut c = room(
        json!({
            "furni":[
                {"id":1,"className":"lamp","location":{"x":0,"y":0}},
                {"id":2,"className":"wf_act_match_to_sshot","location":{"x":1,"y":0}}
            ],
            "wired":{"effects":[{"wiredId":2,"items":[1]}]},
            "bindings":[{"wiredId":2,"furniId":1,"location":{"x":-2,"y":0}}]
        }),
        &["lamp", "wf_act_match_to_sshot"],
    );
    load(&mut c);
    assert!(c.click_tile((1, 2)).is_cancelled());
    c.wait(Duration::from_secs(1));
    let story = c.open(RoomPresets::PANEL).story();
    assert!(
        story.contains("Snapshot position") && !story.contains("Start import"),
        "{story}"
    );
    assert!(c.click_tile((2, 2)).is_cancelled());
    c.wait(Duration::from_secs(1));
    assert!(c.open(RoomPresets::PANEL).story().contains("Start import"));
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
fn spare_uses_a_separate_inventory_id_and_is_returned() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic2"]);
    c.open(RoomPresets::PANEL)
        .click("Settings")
        .pick("Stacking", "Drop a spare")
        .pick("Stack tile size", "2 × 2")
        .click("Done");
    for x in 0..=7 {
        for y in 0..=7 {
            c.when(|| Room.height((x, y)), Some(0.0))
        }
    }
    load(&mut c);
    assert!(c.click_tile((5, 5)).is_cancelled());
    c.wait(Duration::from_secs(1));
    c.open(RoomPresets::PANEL)
        .click("Choose stack tile location");
    // Its upper-right edge overlaps the layout, so it must remain in pick mode.
    assert!(c.click_tile((4, 4)).is_cancelled());
    assert!(c.click_tile((1, 1)).is_cancelled());
    c.open(RoomPresets::PANEL).click("Start import");
    assert!(c.question().is_some());
    assert!(!c.did(|| Inventory.place_at(-2, (1, 1))));
    c.say_yes();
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
fn rejected_variable_save_never_advances_to_the_effect() {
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
    c.open(RoomPresets::PANEL).click("Start import");
    c.say_yes();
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
