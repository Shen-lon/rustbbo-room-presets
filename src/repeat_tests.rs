//! Consecutive and one-click pastes in the SDK test room.
use super::*;
const PANEL: plugins::windows::Opener = RoomPresets::PANEL;
const SECOND: Duration = Duration::from_secs(1);

#[test]
fn compact_toolbox_shows_three_actions_and_only_offers_last_copy_when_available() {
    let mut c = room(lamp(), &["lamp"]);
    c.command(":build");
    let story = c.open(RoomPresets::TOOLBOX).story();
    assert_eq!(story.matches("button \"").count(), 3, "{story}");
    assert!(!story.contains("Last copy"));
    c.open(RoomPresets::TOOLBOX).click("Move");
    c.open(RoomPresets::MOVE_WINDOW)
        .click("Multi-select")
        .click("Filter by class");
    assert!(c.open(RoomPresets::MOVE_WINDOW).shows("Pick to include"));
    c.command(":build");
    c.open(RoomPresets::TOOLBOX).click("Paste");
    assert!(c.open(PANEL).tab("Settings").shows("Furniture"));
    c.open(PANEL).tab("Paste").click("From clipboard");
    c.wait(Duration::from_secs(3));
    assert!(c.open(PANEL).shows("Paste preview"));
    no_live_changes(&c);
}

#[test]
fn duplicate_picks_the_source_once_preserves_the_name_and_opens_preview() {
    for (action, area) in [("Duplicate tile", false), ("Duplicate area", true)] {
        let mut c = room(lamp(), &["lamp"]);
        c.has_furni("lamp");
        c.when(
            || Furniture.all(),
            vec![Furni {
                id: 44.into(),
                class: owned(-7, "lamp").class,
                tile: Some((7, 8).into()),
                ..Default::default()
            }],
        );
        c.open(PANEL).tab("Copy").write("Save name", "Keep me");
        c.command(":build");
        c.open(RoomPresets::TOOLBOX).click("Copy");
        c.open(PANEL).click(action);
        assert!(c.click_tile((7, 8)).is_cancelled());
        if area {
            assert!(c.plugin().snapshot.is_none());
            assert!(c.click_tile((8, 9)).is_cancelled());
        }
        c.wait(Duration::from_secs(5));
        let story = c.open(PANEL).story();
        assert!(story.contains("Paste preview"), "{story}");
        assert_eq!(c.plugin().label, "Keep me");
        assert!(c.plugin().last.is_empty());
        assert!(!c.plugin().latest.is_empty());
        assert!(!c.done().iter().any(|s| s.contains("Storage.write_bytes")));
        assert!(c.click_tile((3, 4)).is_cancelled());
        c.wait(SECOND);
        assert!(c.open(PANEL).shows("Paste here"));
        mock_preview(&mut c, &lamp(), (5, 5), 0.);
        assert!(c.click_tile((5, 5)).is_cancelled());
        c.wait(SECOND);
        assert!(c.open(PANEL).shows("Starting tile (5, 5)"));
        c.command(":build");
        c.open(RoomPresets::TOOLBOX).click("Last copy");
        c.wait(SECOND);
        assert!(!c.open(PANEL).shows("Paste here"));
        no_live_changes(&c);
    }
}

#[test]
fn repeating_rechecks_inventory_and_requires_a_new_pin_and_paste() {
    for auto in [false, true] {
        let mut c = room(lamp(), &["lamp", "lamp"]);
        load(&mut c);
        c.click_tile((3, 4));
        c.wait(SECOND);
        if auto {
            c.open(PANEL).toggle("Repeat paste");
        }
        c.open(PANEL).click("Paste here");
        c.wait(SECOND);
        assert!(c.did(|| Inventory.place_at(-2, (3, 4))));
        c.when(|| Inventory.furni(), vec![owned(-1, "lamp")]);
        placed(&mut c, owned(-2, "lamp"), 941, (3, 4));
        c.wait(SECOND);
        if !auto {
            c.open(PANEL).click("Paste again");
        }
        c.forget();
        c.wait(SECOND);
        let story = c.open(PANEL).story();
        assert!(
            story.contains("Paste preview") && !story.contains("Paste here"),
            "{story}"
        );
        mock_preview(&mut c, &lamp(), (4, 5), 0.);
        assert!(c.click_tile((4, 5)).is_cancelled());
        c.wait(SECOND);
        no_live_changes(&c);
        c.open(PANEL).click("Paste here");
        c.wait(SECOND);
        assert!(c.did(|| Inventory.place_at(-1, (4, 5))));
    }
}

fn open_save(c: &mut Client<RoomPresets>) -> String {
    c.open(PANEL).tab("Paste").click("bedroom.json");
    c.open(PANEL).story()
}

fn saved(classes: &[&str]) -> Client<RoomPresets> {
    let mut c = room(lamp(), classes);
    c.when(|| Storage.names(), vec!["bedroom.json".into()]);
    c.when(
        || Storage.read_bytes("bedroom.json"),
        Some(lamp().to_string().into_bytes()),
    );
    c
}

#[test]
fn last_copy_is_a_button_that_opens_only_the_preview() {
    let mut c = Client::with(RoomPresets {
        stacking: supply::NATURAL.into(),
        latest: lamp().to_string().into_bytes(),
        last: "lamp.json".into(),
        ..Default::default()
    });
    c.room_is_mine();
    c.when(|| Wired.can_edit(), true);
    c.when(|| Inventory.furni(), vec![owned(-22, "lamp")]);
    let story = c.open(PANEL).tab("Paste").story();
    assert!(
        story.contains("button \"Last copy\"") && story.contains("button \"From clipboard\""),
        "{story}"
    );
    c.open(PANEL).click("Last copy");
    c.wait(Duration::from_secs(3));
    assert!(c.open(PANEL).shows("Paste preview"));
    assert!(c.question().is_none());
    no_live_changes(&c);
}

#[test]
fn repeat_named_save_goes_straight_to_a_new_preview_and_cannot_reuse_consumed_ids() {
    let mut c = saved(&["lamp", "lamp"]);
    open_save(&mut c);
    c.wait(Duration::from_secs(3));
    for (i, id) in [-2, -1].into_iter().enumerate() {
        let destination = (3 + i as i32, 4);
        mock_preview(&mut c, &lamp(), destination, 0.);
        assert!(c.click_tile(destination).is_cancelled());
        c.wait(SECOND);
        no_live_changes(&c);
        c.open(PANEL).click("Paste here");
        assert!(c.question().is_none());
        c.wait(SECOND);
        assert!(c.did(|| Inventory.place_at(id, destination)));
        assert_eq!(
            c.done().iter().filter(|s| s.contains("place_at")).count(),
            1
        );
        placed(&mut c, owned(id, "lamp"), 610 + i as i32, destination);
        c.wait(SECOND);
        assert!(c.open(PANEL).shows("Paste complete"));
        c.open(PANEL).click("Back");
        let remaining = if i == 0 {
            vec![owned(-1, "lamp")]
        } else {
            vec![]
        };
        c.when(|| Inventory.furni(), remaining);
        c.forget();
        let story = open_save(&mut c);
        for slow in ["Checking", "Reading JSON", "Paste here"] {
            assert!(!story.contains(slow), "{story}");
        }
        assert!(
            story.contains(if i == 0 {
                "Click a tile or enter X and Y"
            } else {
                "Missing furniture"
            }),
            "{story}"
        );
        no_live_changes(&c);
    }
}

#[test]
fn cache_requires_the_same_document_and_link_policy_and_resets_on_room_exit() {
    let mut c = saved(&["lamp"]);
    open_save(&mut c);
    c.wait(Duration::from_secs(3));
    c.open(PANEL).click("Back");
    c.open(PANEL).tab("Paste").toggle("Keep outside links");
    let changed = open_save(&mut c);
    assert!(changed.contains("Reading JSON"), "{changed}");
    c.wait(Duration::from_secs(3));
    c.open(PANEL).click("Back");
    let edited = lamp().to_string().replace("lamp", "chair");
    c.when(
        || Storage.read_bytes("bedroom.json"),
        Some(edited.into_bytes()),
    );
    assert!(open_save(&mut c).contains("Reading JSON"));
    c.wait(Duration::from_secs(3));
    assert!(c.open(PANEL).shows("1 × chair"));
    c.open(PANEL).click("Back");
    assert!(c.plugin().prepared.is_some());
    c.happens(RoomLeft { id: 1 });
    assert!(c.plugin().prepared.is_none());
    no_live_changes(&c);
}

#[test]
fn repeat_of_a_partial_paste_can_use_the_full_save_again() {
    let json = json!({"furni":[
        {"id":1,"className":"lamp","location":{"x":0,"y":0}},
        {"id":2,"className":"chair","location":{"x":1,"y":0}}
    ]});
    let mut c = room(json, &["lamp"]);
    load(&mut c);
    c.open(PANEL).click("Paste the preset anyway");
    c.wait(Duration::from_secs(2));
    c.click_tile((3, 4));
    c.wait(SECOND);
    c.open(PANEL).click("Paste here");
    c.wait(SECOND);
    placed(&mut c, owned(-1, "lamp"), 411, (3, 4));
    c.wait(SECOND);
    assert!(c.open(PANEL).shows("Pasted with skips"));
    c.open(PANEL).click("Back");
    c.when(
        || Inventory.furni(),
        vec![owned(-4, "chair"), owned(-9, "lamp")],
    );
    c.open(PANEL).tab("Paste").click("From clipboard");
    let panel = c.open(PANEL).story();
    assert!(
        panel.contains("2 items") && !panel.contains("Skipping") && !panel.contains("Checking"),
        "{panel}"
    );
}

#[test]
fn automatic_drop_uses_free_floor_and_only_prompts_if_that_fails() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic"]);
    c.open(PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    c.when(
        || Room.tiles(),
        vec![(0, 0).into(), (3, 4).into(), (4, 4).into(), (7, 7).into()],
    );
    c.when(|| Room.height((4, 4)), Some(1.0));
    load(&mut c);
    c.click_tile((3, 4));
    c.wait(SECOND);
    let story = c.open(PANEL).story();
    assert!(
        story.contains("Stack tile at (7, 7)") && story.contains("Paste here"),
        "{story}"
    );
    assert!(!story.contains("stack tile spot") && !story.contains("Select where to drop"));
    c.open(PANEL).click("Paste here");
    assert!(c.question().is_none());
    c.wait(SECOND);
    assert!(c.did(|| Inventory.place_at(-2, (7, 7))));
    assert!(!c.did(|| Inventory.place_at(-1, (3, 4))));
    placed(&mut c, owned(-2, "tile_stackmagic"), 981, (7, 7));
    c.wait(SECOND);
    assert!(c.did(|| Inventory.place_at(-1, (3, 4))));
}

#[test]
fn blocked_room_preserves_destination_and_requests_a_manual_spot() {
    let mut c = room(lamp(), &["lamp", "tile_stackmagic"]);
    c.open(PANEL)
        .tab("Settings")
        .pick("Stacking", "Drop a spare")
        .tab("Copy");
    c.when(|| Room.tiles(), vec![(0, 0).into(), (3, 4).into()]);
    load(&mut c);
    c.click_tile((3, 4));
    c.wait(SECOND);
    let story = c.open(PANEL).story();
    assert!(
        story.contains("Select where to drop the stack tile") && !story.contains("Paste here"),
        "{story}"
    );
    no_live_changes(&c);
    assert!(c.click_tile((0, 0)).is_cancelled());
    assert!(!c.open(PANEL).shows("Paste here"));
    assert!(c.click_tile((8, 8)).is_cancelled());
    let story = c.open(PANEL).story();
    assert!(
        story.contains("Starting tile (3, 4)")
            && story.contains("Stack tile at (8, 8)")
            && story.contains("Paste here"),
        "{story}"
    );
    no_live_changes(&c);
}
